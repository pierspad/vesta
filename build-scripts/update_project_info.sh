#!/bin/bash
# ===========================================================================
# update_project_info.sh
# Reads metadata from PKGBUILD (Single Source of Truth) and propagates it
# across the project: tauri.conf.json, Cargo.toml, package.json, .desktop,
# flatpak manifest, etc.
# ===========================================================================

set -euo pipefail
export LC_ALL=C

RED='\033[0;31m'
GREEN='\033[0;32m'
YELLOW='\033[1;33m'
BLUE='\033[0;34m'
NC='\033[0m'

# ── Resolve project root ──────────────────────────────────────
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_ROOT="$(dirname "$SCRIPT_DIR")"

PKGBUILD="$SCRIPT_DIR/PKGBUILD"
if [ ! -f "$PKGBUILD" ]; then
    echo -e "${RED}❌ PKGBUILD not found in $SCRIPT_DIR${NC}"
    exit 1
fi

# ── Read fields from PKGBUILD ─────────────────────────────────
read_pkgbuild() {
    grep -Po "^${1}=\\K.*" "$PKGBUILD" | tr -d "'" | tr -d '"'
}

VERSION=$(read_pkgbuild "pkgver")
PKGDESC=$(read_pkgbuild "pkgdesc")
URL=$(read_pkgbuild "url")
LICENSE=$(read_pkgbuild "license" | tr -d '()')
APP_NAME="vesta"
APP_ID="com.vesta.desktop"
BINARY_NAME="vesta"

echo -e "${BLUE}══════════════════════════════════════════════${NC}"
echo -e "${BLUE}  vesta - Update Project Info${NC}"
echo -e "${BLUE}══════════════════════════════════════════════${NC}"
echo -e "  Version:      ${GREEN}${VERSION}${NC}"
echo -e "  Description:  ${GREEN}${PKGDESC}${NC}"
echo -e "  URL:          ${GREEN}${URL}${NC}"
echo -e "  License:      ${GREEN}${LICENSE}${NC}"
echo -e "${BLUE}══════════════════════════════════════════════${NC}"
echo ""

ERRORS=0

# ── Helper: log file update result ────────────────────────────
update_file() {
    local file="$1"
    local description="$2"
    local relative="${file#$PROJECT_ROOT/}"

    if [ ! -f "$file" ]; then
        echo -e "  ${YELLOW}⚠ $relative not found, skipping${NC}"
        return
    fi
    echo -e "  ${GREEN}✓${NC} $relative — $description"
}

# ===========================================================
# 1. tauri.conf.json
# ===========================================================
TAURI_CONF="$PROJECT_ROOT/apps/vesta-gui/src-tauri/tauri.conf.json"
if [ -f "$TAURI_CONF" ]; then
    # Update productName
    sed -i "s/\"productName\": \".*\"/\"productName\": \"${APP_NAME}\"/" "$TAURI_CONF"
    # Update version
    sed -i "s/\"version\": \".*\"/\"version\": \"${VERSION}\"/" "$TAURI_CONF"
    # Update identifier
    sed -i "s/\"identifier\": \".*\"/\"identifier\": \"${APP_ID}\"/" "$TAURI_CONF"
    update_file "$TAURI_CONF" "productName, version, identifier"
else
    echo -e "  ${RED}✗ tauri.conf.json not found${NC}"
    ERRORS=$((ERRORS + 1))
fi

# ===========================================================
# 2. src-tauri/Cargo.toml
# ===========================================================
TAURI_CARGO="$PROJECT_ROOT/apps/vesta-gui/src-tauri/Cargo.toml"
if [ -f "$TAURI_CARGO" ]; then
    SAFE_PKGDESC="${PKGDESC//&/\\&}"
    SAFE_PKGDESC="${SAFE_PKGDESC//\//\\/}"
    sed -i "s/^version = \".*\"/version = \"${VERSION}\"/" "$TAURI_CARGO"
    sed -i "s/^description = \".*\"/description = \"${SAFE_PKGDESC}\"/" "$TAURI_CARGO"
    sed -i "s/^license = \".*\"/license = \"${LICENSE}\"/" "$TAURI_CARGO"
    update_file "$TAURI_CARGO" "version, description, license"
else
    echo -e "  ${RED}✗ src-tauri/Cargo.toml not found${NC}"
    ERRORS=$((ERRORS + 1))
fi

# ===========================================================
# 3. package.json (frontend)
# ===========================================================
PKG_JSON="$PROJECT_ROOT/apps/vesta-gui/package.json"
if [ -f "$PKG_JSON" ]; then
    # Update without requiring jq
    sed -i "s/\"version\": \".*\"/\"version\": \"${VERSION}\"/" "$PKG_JSON"
    update_file "$PKG_JSON" "version"
else
    echo -e "  ${RED}✗ package.json not found${NC}"
    ERRORS=$((ERRORS + 1))
fi

# ===========================================================
# 4. .desktop file (build-scripts)
# ===========================================================
# Both package entry points are needed, but share a single template.
for DESKTOP_FILE in "$SCRIPT_DIR/com.vesta.desktop.desktop" "$SCRIPT_DIR/vesta.desktop"; do
    if [ -f "$DESKTOP_FILE" ]; then
        cat > "$DESKTOP_FILE" <<EOF
[Desktop Entry]
Name=${APP_NAME}
Comment=${PKGDESC}
Exec=${BINARY_NAME}
Icon=${BINARY_NAME}
Type=Application
Categories=AudioVideo;Education;Utility;
Keywords=subtitles;anki;flashcards;translation;sync;video;
StartupNotify=true
Terminal=false
StartupWMClass=${BINARY_NAME}
EOF
        update_file "$DESKTOP_FILE" "name, comment, exec, icon"
    fi
done

# ===========================================================
# 5. Flatpak manifest
# ===========================================================
FLATPAK="$SCRIPT_DIR/com.vesta.desktop.flatpak.yml"
if [ -f "$FLATPAK" ]; then
    sed -i "s/^app-id: .*/app-id: ${APP_ID}/" "$FLATPAK"
    sed -i "s/^command: .*/command: ${BINARY_NAME}/" "$FLATPAK"
    update_file "$FLATPAK" "app-id, command"
fi

# ===========================================================
# 6. Workspace Cargo.toml (internal crate versions)
# ===========================================================
WORKSPACE_CARGO="$PROJECT_ROOT/Cargo.toml"
if [ -f "$WORKSPACE_CARGO" ]; then
    # Update only internal crate versions (lines with path =)
    sed -i "/path = /s/version = \"[^\"]*\"/version = \"${VERSION}\"/" "$WORKSPACE_CARGO"
    update_file "$WORKSPACE_CARGO" "internal crate versions"
fi

# ===========================================================
# 7. Internal crate Cargo.toml package versions (core/lib/cli)
# ===========================================================
# cli/ is included here because check_internal_crate_versions.sh checks it;
# keeping both lists aligned ensures release bumps do not leave CLIs behind.
while IFS= read -r crate_toml; do
    # Update the first occurrence of version in the file ([package] section)
    sed -i "0,/^version = \".*\"/s//version = \"${VERSION}\"/" "$crate_toml"
    update_file "$crate_toml" "package version"
done < <(find "$PROJECT_ROOT/core" "$PROJECT_ROOT/lib" "$PROJECT_ROOT/cli" -mindepth 2 -maxdepth 2 -name Cargo.toml | sort)

# ===========================================================
# 8. Sync Cargo.lock
# ===========================================================
if [ -f "$PROJECT_ROOT/Cargo.lock" ]; then
    echo -e "${YELLOW}Syncing Cargo.lock (cargo update --workspace)...${NC}"
    (
        cd "$PROJECT_ROOT"
        cargo update --workspace
    )
fi

# ===========================================================
# 9. Verify internal version consistency
# ===========================================================
echo ""
echo -e "${YELLOW}🔎 Checking internal crate version consistency...${NC}"
bash "$SCRIPT_DIR/check_internal_crate_versions.sh"

echo ""
if [ $ERRORS -gt 0 ]; then
    echo -e "${RED}⚠ Completed with $ERRORS errors${NC}"
    exit 1
else
    echo -e "${GREEN}✅ All project metadata updated to version ${VERSION}${NC}"
fi

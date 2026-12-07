#!/usr/bin/env bash

set -euo pipefail
export LC_ALL=C

RED='\033[0;31m'
GREEN='\033[0;32m'
YELLOW='\033[1;33m'
NC='\033[0m'

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_ROOT="$(dirname "$SCRIPT_DIR")"
PKGBUILD="$SCRIPT_DIR/PKGBUILD"
WORKSPACE_CARGO="$PROJECT_ROOT/Cargo.toml"

if [ ! -f "$PKGBUILD" ]; then
    echo -e "${RED}❌ PKGBUILD not found in $SCRIPT_DIR${NC}"
    exit 1
fi

if [ ! -f "$WORKSPACE_CARGO" ]; then
    echo -e "${RED}❌ Workspace Cargo.toml not found in $PROJECT_ROOT${NC}"
    exit 1
fi

# Extract pkgver portably (also compatible with Bash on Windows).
VERSION=$(awk -F'=' '/^pkgver[[:space:]]*=/{print $2; exit}' "$PKGBUILD" | tr -d '\r' | sed -e 's/^[[:space:]]*//' -e 's/[[:space:]]*$//' -e 's/^"//' -e 's/"$//' || true)
if [ -z "$VERSION" ]; then
    echo -e "${RED}❌ Unable to read pkgver from PKGBUILD${NC}"
    exit 1
fi

ERRORS=0

check_equals() {
    local label="$1"
    local file="$2"
    local current="$3"

    if [ -z "$current" ]; then
        echo -e "  ${RED}✗${NC} $label — value not found"
        ERRORS=$((ERRORS + 1))
        return
    fi

    if [ "$current" != "$VERSION" ]; then
        echo -e "  ${RED}✗${NC} $label — found $current (expected: $VERSION)"
        ERRORS=$((ERRORS + 1))
    else
        echo -e "  ${GREEN}✓${NC} $label — $current"
    fi
}

check_package_version() {
    local file="$1"
    local relative="${file#$PROJECT_ROOT/}"
    local current

    current=$(sed -n 's/^version = "\([^"]*\)"/\1/p' "$file" | tr -d '\r' | head -n 1)
    if [ -z "$current" ]; then
        echo -e "  ${RED}✗${NC} $relative — package version not found"
        ERRORS=$((ERRORS + 1))
        return
    fi

    if [ "$current" != "$VERSION" ]; then
        echo -e "  ${RED}✗${NC} $relative — version=$current (expected: $VERSION)"
        ERRORS=$((ERRORS + 1))
    else
        echo -e "  ${GREEN}✓${NC} $relative — version=$current"
    fi
}

echo -e "${YELLOW}Checking core/lib/cli package versions (expected: $VERSION)...${NC}"
while IFS= read -r crate_toml; do
    check_package_version "$crate_toml"
done < <(find "$PROJECT_ROOT/core" "$PROJECT_ROOT/lib" "$PROJECT_ROOT/cli" -mindepth 2 -maxdepth 2 -name Cargo.toml | sort)

echo -e "${YELLOW}Checking GUI app version consistency (expected: $VERSION)...${NC}"

# 1. package.json
PKG_JSON="$PROJECT_ROOT/apps/vesta-gui/package.json"
if [ -f "$PKG_JSON" ]; then
    FRONTEND_VERSION=$(sed -n 's/.*"version": "\([^"]*\)".*/\1/p' "$PKG_JSON" | head -n 1 | tr -d '\r')
    check_equals "apps/vesta-gui/package.json" "$PKG_JSON" "$FRONTEND_VERSION"
else
    echo -e "  ${RED}✗${NC} apps/vesta-gui/package.json not found"
    ERRORS=$((ERRORS + 1))
fi

# 2. tauri.conf.json
TAURI_CONF="$PROJECT_ROOT/apps/vesta-gui/src-tauri/tauri.conf.json"
if [ -f "$TAURI_CONF" ]; then
    TAURI_VERSION=$(sed -n 's/.*"version": "\([^"]*\)".*/\1/p' "$TAURI_CONF" | head -n 1 | tr -d '\r')
    check_equals "apps/vesta-gui/src-tauri/tauri.conf.json" "$TAURI_CONF" "$TAURI_VERSION"
else
    echo -e "  ${RED}✗${NC} apps/vesta-gui/src-tauri/tauri.conf.json not found"
    ERRORS=$((ERRORS + 1))
fi

# 3. src-tauri/Cargo.toml
TAURI_CARGO="$PROJECT_ROOT/apps/vesta-gui/src-tauri/Cargo.toml"
if [ -f "$TAURI_CARGO" ]; then
    TAURI_CARGO_VERSION=$(sed -n 's/^version = "\([^"]*\)"/\1/p' "$TAURI_CARGO" | head -n 1 | tr -d '\r')
    check_equals "apps/vesta-gui/src-tauri/Cargo.toml" "$TAURI_CARGO" "$TAURI_CARGO_VERSION"
else
    echo -e "  ${RED}✗${NC} apps/vesta-gui/src-tauri/Cargo.toml not found"
    ERRORS=$((ERRORS + 1))
fi

# 4. Cargo.lock
WORKSPACE_LOCK="$PROJECT_ROOT/Cargo.lock"
if [ -f "$WORKSPACE_LOCK" ]; then
    LOCK_VERSION=$(awk '
        /^\[\[package\]\]$/ { in_pkg=0; seen_pkg=1; next }
        seen_pkg && /^name = "vesta"$/ { in_pkg=1; next }
        in_pkg && /^version = / {
            value=$3
            gsub(/"/, "", value)
            print value
            exit
        }
    ' "$WORKSPACE_LOCK" | tr -d '\r')
    check_equals "Cargo.lock" "$WORKSPACE_LOCK" "$LOCK_VERSION"
else
    echo -e "  ${RED}✗${NC} Cargo.lock not found"
    ERRORS=$((ERRORS + 1))
fi

echo -e "${YELLOW}Checking [workspace.dependencies] internal crates...${NC}"
# Validate every `path = "./..."` entry in [workspace.dependencies] (including
# vesta-cli), and verify every crate under core/*/ and lib/*/ is declared there.
SEEN_WS_CRATES=" "
while IFS='|' read -r crate dep_path declared; do
    [ -z "$crate" ] && continue
    SEEN_WS_CRATES="${SEEN_WS_CRATES}${crate} "
    crate_dir="$PROJECT_ROOT/${dep_path#./}"
    if [ ! -f "$crate_dir/Cargo.toml" ]; then
        echo -e "  ${RED}✗${NC} Cargo.toml — workspace dependency $crate path '$dep_path' not found"
        ERRORS=$((ERRORS + 1))
        continue
    fi
    if [ -z "$declared" ]; then
        echo -e "  ${RED}✗${NC} Cargo.toml — dependency $crate missing version"
        ERRORS=$((ERRORS + 1))
        continue
    fi
    if [ "$declared" != "$VERSION" ]; then
        echo -e "  ${RED}✗${NC} Cargo.toml — $crate version=$declared (expected: $VERSION)"
        ERRORS=$((ERRORS + 1))
    else
        echo -e "  ${GREEN}✓${NC} Cargo.toml — $crate version=$declared"
    fi
done < <(awk '
    /^\[workspace\.dependencies\]/ { in_ws=1; next }
    /^\[/ { if (in_ws) exit }
    in_ws && /path[[:space:]]*=/ {
        sub(/\r$/, "")
        line = $0
        if (match(line, /^[[:space:]]*[A-Za-z0-9_-]+/)) {
            crate = substr(line, RSTART, RLENGTH)
            gsub(/^[[:space:]]+|[[:space:]]+$/, "", crate)
        } else {
            next
        }
        dep_path = ""
        if (match(line, /path[[:space:]]*=[[:space:]]*"[^"]*"/)) {
            dep_path = substr(line, RSTART, RLENGTH)
            sub(/^path[[:space:]]*=[[:space:]]*"/, "", dep_path)
            sub(/"$/, "", dep_path)
        }
        ver = ""
        if (match(line, /version[[:space:]]*=[[:space:]]*"[^"]*"/)) {
            ver = substr(line, RSTART, RLENGTH)
            sub(/^version[[:space:]]*=[[:space:]]*"/, "", ver)
            sub(/"$/, "", ver)
        }
        if (dep_path ~ /^\.\//) {
            print crate "|" dep_path "|" ver
        }
    }
' "$WORKSPACE_CARGO")

while IFS= read -r crate_toml; do
    crate=$(sed -n 's/^name = "\([^"]*\)"/\1/p' "$crate_toml" | tr -d '\r' | head -n 1)
    if [ -z "$crate" ]; then
        echo -e "  ${RED}✗${NC} ${crate_toml#$PROJECT_ROOT/} — package name not found"
        ERRORS=$((ERRORS + 1))
        continue
    fi

    case "$SEEN_WS_CRATES" in
        *" $crate "*) ;;
        *)
            echo -e "  ${RED}✗${NC} Cargo.toml — dependency $crate with path not found in [workspace.dependencies]"
            ERRORS=$((ERRORS + 1))
            ;;
    esac
done < <(find "$PROJECT_ROOT/core" "$PROJECT_ROOT/lib" -mindepth 2 -maxdepth 2 -name Cargo.toml | sort)

echo ""
if [ "$ERRORS" -gt 0 ]; then
    echo -e "${RED}❌ Internal crate version check failed (${ERRORS} errors)${NC}"
    exit 1
fi

echo -e "${GREEN}✅ Internal crate versions verified (${VERSION})${NC}"

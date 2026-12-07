#!/usr/bin/env bash
# ci-push-aur.sh — AUR publisher invoked by .github/workflows/aur-publish.yml.
# Executed as an unprivileged user inside an archlinux:base-devel container.

set -euo pipefail
export LC_ALL=C

SCRIPT_DIR="/workspace/build-scripts"
cd "$SCRIPT_DIR"

PKGBUILD="$SCRIPT_DIR/PKGBUILD"
CHECK_SCRIPT="$SCRIPT_DIR/check_internal_crate_versions.sh"

# update_project_info.sh is NOT run in CI: it uses sed -i on workspace files
# (tauri.conf.json, Cargo.toml, etc.) where the container lacks write access.
# All version files are already updated before tagging; the only runtime update
# is the .deb checksum, which updpkgsums writes directly to PKGBUILD.

PROJECT_NAME="$(awk -F'=' '/^pkgname[[:space:]]*=/{print $2; exit}' "$PKGBUILD" | tr -d '\r' | sed -e 's/^[[:space:]]*//' -e 's/[[:space:]]*$//')"
if [ -z "$PROJECT_NAME" ]; then
    echo "Error: unable to read pkgname from PKGBUILD" >&2
    exit 1
fi

AUR_REMOTE_URL="ssh://aur@aur.archlinux.org/${PROJECT_NAME}.git"
AUR_REPO_DIR="$HOME/aur-repo"

echo "Checking internal crate version consistency..."
bash "$CHECK_SCRIPT"

echo "Cloning AUR repo (fresh)..."
git clone --depth 1 "$AUR_REMOTE_URL" "$AUR_REPO_DIR"

echo "Updating checksums with updpkgsums..."
# updpkgsums rewrites PKGBUILD in-place, so copy it to a writable directory:
# /workspace is owned by root (mounted from the runner), not builder.
WORK_DIR="$HOME/pkgbuild-work"
mkdir -p "$WORK_DIR"
cp "$PKGBUILD" "$WORK_DIR/PKGBUILD"
cd "$WORK_DIR"
updpkgsums

echo "Generating .SRCINFO..."
makepkg --printsrcinfo > .SRCINFO

echo "Copying files into AUR repository..."
cp PKGBUILD .SRCINFO "$AUR_REPO_DIR/"

cd "$AUR_REPO_DIR"
git config user.email "aur-bot@vesta-ci"
git config user.name "Vesta CI"
git add -A

if git diff --staged --quiet; then
    echo "No changes to push to AUR, exiting cleanly."
    exit 0
fi

VERSION=$(awk -F'=' '/^pkgver[[:space:]]*=/{print $2; exit}' PKGBUILD | tr -d '\r' | sed -e 's/^[[:space:]]*//' -e 's/[[:space:]]*$//')

echo "Committing and pushing to AUR (v${VERSION})..."
git commit -m "Update to v${VERSION}"
git push
echo "Push to AUR completed."

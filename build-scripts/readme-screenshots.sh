#!/usr/bin/env bash
# Run after npm ci in apps/vesta-gui. Uses the real Svelte UI with mock desktop IPC.
set -euo pipefail
cd "$(dirname "$0")/../apps/vesta-gui"
command -v cwebp >/dev/null || { echo "Install libwebp tools (cwebp)." >&2; exit 1; }
if [[ -z "${VESTA_TEST_CHROMIUM:-}" ]] && command -v chromium >/dev/null; then
  export VESTA_TEST_CHROMIUM="$(command -v chromium)"
fi
VITE_README_DEMO="$(node -p 'require("./package.json").version')" VESTA_README=1 ./node_modules/.bin/playwright test readme.spec.mjs --workers=1

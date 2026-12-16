#!/usr/bin/env bash
# Validate installed paths in extracted Linux packages, without system installation.
set -euo pipefail
unset LD_LIBRARY_PATH
prefix=$(realpath "${1:?expected extracted usr or app directory}")
test ! -e "$prefix/bin/vesta-benchmark" || { echo "Developer benchmark in installer" >&2; exit 1; }
library="$prefix/lib/vesta/libvesta-whisper.so"
test -s "$library"
for name in vesta vesta-cli; do
    binary="$prefix/bin/$name"
    dependencies=$(ldd "$binary")
    resolved=$(awk '$1 == "libvesta-whisper.so" && $2 == "=>" {print $3}' <<< "$dependencies")
    test "$resolved" -ef "$library" || { echo "Wrong Whisper library for $name" >&2; exit 1; }
    if [[ "$name" == vesta-cli ]] && grep -Eq 'libgtk-|libwebkit' <<< "$dependencies"; then
        echo 'Headless CLI links desktop libraries' >&2
        exit 1
    fi
    "$binary" --version
    "$binary" transcribe run --help >/dev/null
    "$binary" mcp --help >/dev/null
done

# A correct RUNPATH alone cannot rule out a second, statically linked shader set.
PYTHONPATH="$(dirname "$0")" python3 - "$prefix/bin" <<'PY'
import sys
from pathlib import Path
from performance import binaries

items, _ = binaries(Path(sys.argv[1]))
if not items['libvesta-whisper.so']['spirv_bytes']:
    sys.exit('Whisper library has no Vulkan shaders')
for name in ('vesta', 'vesta-cli'):
    if items[name]['spirv_bytes']:
        sys.exit(f'{name} still embeds Vulkan shaders')
PY

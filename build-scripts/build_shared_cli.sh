#!/usr/bin/env bash
# Stage the native backend from this exact Cargo invocation, even on a cache hit.
set -euo pipefail
cd "$(dirname "$0")/.."
export VESTA_SHARED_WHISPER=1
cargo build --release --locked -p vesta-cli --features vulkan --message-format=json-render-diagnostics |
  python3 -c '
import json, pathlib, shutil, sys, tempfile
outputs = []
success = False
for m in map(json.loads, sys.stdin):
    if m["reason"] == "build-script-executed" and "whisper-rs-sys" in m["package_id"]:
        outputs.append(pathlib.Path(m["out_dir"]) / "libvesta-whisper.so")
    if m["reason"] == "build-finished":
        success = m["success"]
if not success:
    sys.exit("CLI build failed")
source, = outputs
dest = pathlib.Path("target/lib/vesta")
dest.mkdir(parents=True, exist_ok=True)
with tempfile.TemporaryDirectory(dir=dest) as tmp:
    staged = pathlib.Path(tmp) / source.name
    shutil.copyfile(source, staged)
    staged.replace(dest / source.name)
'
target/release/vesta-cli --version

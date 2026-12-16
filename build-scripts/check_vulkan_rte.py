"""Compile the nested includes used by GGML rope shaders with the runner's SDK."""
from pathlib import Path
import subprocess
import tempfile

SHADERS = (Path(__file__).resolve().parents[1] /
           'vendor/whisper-rs-sys-0.15.0/whisper.cpp/ggml/src/ggml-vulkan/vulkan-shaders')


def main():
    with tempfile.TemporaryDirectory() as tmp:
        source = Path(tmp) / 'rte_test.comp'
        source.write_text('#version 450\n#include "rte.glsl"\n#include "rope_params.glsl"\nvoid main() {}\n')
        for enabled in (0, 1):
            cmd = ['glslc', '-I', str(SHADERS), f'-DRTE16={enabled}', '--target-env=vulkan1.2', str(source)]
            expanded = subprocess.check_output([*cmd, '-E'], text=True)
            if expanded.count('spirv_execution_mode') != enabled:
                raise SystemExit(f'Unexpected RTE declarations with RTE16={enabled}')
            subprocess.run([*cmd, '-O', '-o', Path(tmp) / 'test.spv'], check=True)


if __name__ == '__main__':
    main()

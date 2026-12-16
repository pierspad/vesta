"""Compile the real GGML RoPE variants with the runner's Vulkan SDK."""
from pathlib import Path
import subprocess
import tempfile

SHADERS = (Path(__file__).resolve().parents[1] /
           'vendor/whisper-rs-sys-0.15.0/whisper.cpp/ggml/src/ggml-vulkan/vulkan-shaders')


def main():
    with tempfile.TemporaryDirectory() as tmp:
        output = Path(tmp) / 'test.spv'
        for variant in ('norm', 'neox', 'multi', 'vision'):
            source = SHADERS / f'rope_{variant}.comp'
            for enabled in (0, 1):
                cmd = ['glslc', '-DA_TYPE=float16_t', '-DROPE_D_TYPE=float16_t',
                       f'-DRTE16={enabled}', '--target-env=vulkan1.2', str(source)]
                expanded = subprocess.check_output([*cmd, '-E'])
                if expanded.count(b'spirv_execution_mode') != enabled:
                    raise SystemExit(f'Unexpected RTE declarations in {source.name} with RTE16={enabled}')
                subprocess.run([*cmd, '-O', '-o', output], check=True)
                subprocess.run(['spirv-val', '--target-env', 'vulkan1.2', output], check=True)


if __name__ == '__main__':
    main()

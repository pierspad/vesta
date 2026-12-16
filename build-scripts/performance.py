#!/usr/bin/env python3
"""Measure Linux release binaries with deterministic, private-media-free fixtures."""
import argparse
from collections import Counter
import mmap
import struct
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import shutil
import signal
import statistics
import subprocess
import tempfile
import time

from quality_smoke import validate_package

MODEL_HASH = 'e8770c967605983d1570cdf5352041dfb68fa0c21664f49f47b155abd3e0e318'
MODEL = 'paddleocr-v4-mobile-latin'
LINES = ['Hello world', 'Good morning', 'See you soon', 'Have a nice day', 'Thank you',
         'How are you', 'See you tomorrow', 'Welcome home', 'Good evening', 'Good night']


def distance(a, b):
    row = list(range(len(b) + 1))
    for i, x in enumerate(a, 1):
        next_row = [i]
        for j, y in enumerate(b, 1):
            next_row.append(min(row[j] + 1, next_row[-1] + 1, row[j-1] + (x != y)))
        row = next_row
    return row[-1]


def errors(srt):
    def normalize(text):
        return re.sub('[^a-z0-9]+', ' ', text.lower()).strip()
    expected = normalize(' '.join(LINES))
    actual = normalize(' '.join(' '.join(block.splitlines()[2:])
                                for block in re.split(r'\n\s*\n', srt.strip())))
    if not actual:
        raise ValueError('OCR returned no text')
    return {'cer': distance(expected, actual) / len(expected),
            'wer': distance(expected.split(), actual.split()) / len(expected.split())}


def shader_sizes(data):
    """Count complete little-endian SPIR-V modules, excluding linker padding."""
    modules = Counter()
    for match in re.finditer(rb'\x03\x02\x23\x07', data):
        start = match.start()
        if start + 20 > len(data) or data[start+16:start+20] != bytes(4):
            continue
        pos = start + 20
        end = None
        while pos + 4 <= len(data):
            opcode, words = struct.unpack_from('<HH', data, pos)
            if not words or pos + words*4 > len(data):
                break
            pos += words*4
            if opcode == 56 and words == 1:  # OpFunctionEnd
                end = pos
                if data[pos:pos+2] != b'\x36\x00':  # another OpFunction
                    break
        if end:
            modules[(hashlib.sha256(data[start:end]).digest(), end-start)] += 1
    return modules


def shader_bytes(modules):
    return sum(size*count for (_, size), count in modules.items())


def binaries(base):
    items, modules = {}, {}
    paths = [base / name for name in ('vesta', 'vesta-cli', 'vesta-flashcards')]
    backend = 'libvesta-whisper.so'
    linked = any(path.is_file() and f'[{backend}]' in subprocess.check_output(
        ['readelf', '-d', path], text=True) for path in paths[:2])
    if linked:
        library = base.parent / 'lib' / 'vesta' / backend
        if not library.is_file():
            raise FileNotFoundError(library)
        paths.append(library)
    for path in paths:
        name = path.name
        if path.is_file():
            with path.open('rb') as f, mmap.mmap(f.fileno(), 0, access=mmap.ACCESS_READ) as data:
                modules[name] = shader_sizes(data)
            items[name] = dict(binary(path), spirv_bytes=shader_bytes(modules[name]))
    shared = shader_bytes(modules.get('vesta', Counter()) & modules.get('vesta-cli', Counter()))
    return items, shared


def binary(path):
    sections = {}
    for line in subprocess.check_output(['size', '-A', path], text=True).splitlines():
        fields = line.split()
        if len(fields) == 3 and fields[0].startswith('.') and fields[1].isdigit():
            sections[fields[0]] = int(fields[1])
    return {'bytes': path.stat().st_size, 'sections': sections}


def rss(pid):
    # Include children launched from any Tokio worker, not only the main thread.
    base = Path('/proc') / str(pid)
    try:
        children = set()
        for task in (base / 'task').iterdir():
            try:
                children.update((task / 'children').read_text().split())
            except OSError:
                pass
        own = int((base / 'statm').read_text().split()[1]) * os.sysconf('SC_PAGE_SIZE')
        return own + sum(rss(child) for child in children)
    except (OSError, IndexError):
        return 0


def measure(command, cwd, env):
    with tempfile.TemporaryFile() as output:
        start = time.monotonic()
        proc = subprocess.Popen(command, stdout=output, cwd=cwd, env=env, start_new_session=True)
        peak = 0
        try:
            while proc.poll() is None:
                if time.monotonic() - start > 120:
                    raise TimeoutError('Benchmark exceeded two minutes')
                peak = max(peak, rss(proc.pid))
                try:
                    proc.wait(timeout=0.01)
                except subprocess.TimeoutExpired:
                    pass
        finally:
            if proc.poll() is None:
                os.killpg(proc.pid, signal.SIGKILL)
                proc.wait()
        elapsed = time.monotonic() - start
        if proc.returncode:
            raise subprocess.CalledProcessError(proc.returncode, command)
        output.seek(0)
        return {'seconds': elapsed, 'rss_bytes': peak}, output.read()


def fixtures(root):
    (root / 'input.srt').write_text(''.join(
        f'{i+1}\n00:00:{2*i:02},000 --> 00:00:{2*i+1:02},500\n{text}\n\n'
        for i, text in enumerate(LINES)))
    subprocess.run(['ffmpeg', '-v', 'error', '-f', 'lavfi', '-i', 'color=black:s=960x540:r=10:d=20',
                    '-f', 'lavfi', '-i', 'sine=frequency=440:sample_rate=16000:duration=20',
                    '-vf', "subtitles=input.srt:force_style='FontName=DejaVu Sans,FontSize=22'",
                    '-c:v', 'libx264', '-threads', '2', '-preset', 'ultrafast', '-c:a', 'aac',
                    'input.mp4'], cwd=root, check=True, timeout=60)


def workloads(cli, root, samples, model):
    fixtures(root)
    env = dict(os.environ, VESTA_MAX_JOBS='2', VESTA_OCR_CACHE_DIR=str(root))
    common = ['--target', 'input.srt', '--video', 'input.mp4', '--jobs', '2',
              '--no-optimize', '--no-video', '--deck', 'VestaBenchmark']
    commands = {'startup': ['--version'],
                'preview': ['flashcards', 'preview', *common, '--json'],
                'apkg': ['flashcards', 'generate', *common, '--format', 'apkg']}
    if model:
        if hashlib.sha256(model.read_bytes()).hexdigest() != MODEL_HASH:
            raise ValueError('Unexpected OCR model digest')
        shutil.copyfile(model, root / (MODEL + '.onnx'))
        commands['ocr'] = ['ocr', 'run', '-i', 'input.mp4', '--roi', '0,0.70,1,0.30',
                           '--fps', '3', '--model', MODEL, '--provider', 'local_ocr', '--quiet']
    results = {}
    for name, args in commands.items():
        runs = []
        for i in range(samples + 1):
            dest = root / (f'{name}-{i}' + ('.srt' if name == 'ocr' else ''))
            extra = [] if name == 'startup' else ['--output', dest]
            run, output = measure([cli, *args, *extra], root, env)
            if name == 'preview' and json.loads(output)['active'] != len(LINES):
                raise ValueError('Preview count changed')
            if name == 'apkg':
                package, = dest.rglob('*.apkg')
                validate_package(package, len(LINES))
                run['cards_per_second'] = len(LINES) / run['seconds']
            if name == 'ocr':
                run.update(errors(dest.read_text()))
                run['cues_per_second'] = len(LINES) / run['seconds']
            # One sample can miss nearly the entire lifetime of a short process.
            if name in ('startup', 'preview'):
                del run['rss_bytes']
            if i:
                runs.append(run)
        results[name] = {'runs': runs, 'median': {
            key: statistics.median(r[key] for r in runs) for key in runs[0]
            if key != 'rss_bytes' or all(r[key] for r in runs)}}
    return results


def installed_bytes(report):
    return sum(report['binaries'].get(name, {}).get('bytes', 0)
               for name in ('vesta', 'vesta-cli', 'libvesta-whisper.so'))


def compare(now, previous):
    if not previous or now['profile'] != previous.get('profile'):
        return []
    warnings = []
    old_total = installed_bytes(previous)
    new_total = installed_bytes(now)
    if old_total and new_total > old_total * 1.05:
        warnings.append(f'Combined desktop and CLI size increased by {new_total/old_total-1:.1%}')
    for name, item in now['binaries'].items():
        old = previous['binaries'].get(name, {}).get('bytes')
        if old and item['bytes'] > old * 1.05:
            warnings.append(f'{name} size increased by {item["bytes"]/old-1:.1%}')
    for ext, size in now.get('packages', {}).items():
        old = previous.get('packages', {}).get(ext)
        if old and size > old * 1.05:
            warnings.append(f'{ext} package increased by {size/old-1:.1%}')
    for name, item in now['workloads'].items():
        old = previous['workloads'].get(name, {}).get('median', {})
        for key, value in item['median'].items():
            if key not in old:
                continue
            delta = value - old[key]
            if key in ('cer', 'wer') and delta > 0.01:
                warnings.append(f'{name} {key} increased by {delta*100:.2f} percentage points')
            if key in ('seconds', 'rss_bytes') and old[key] and delta > max(old[key]*0.20, 0.005):
                warnings.append(f'{name} {key} increased by {delta/old[key]:.1%}')
    return warnings


def markdown(report):
    lines = ['## Vesta performance', '', '| Binary | MiB | Code MiB | Read-only data MiB | SPIR-V MiB |',
             '|---|---:|---:|---:|---:|']
    for name, item in report['binaries'].items():
        sections = item['sections']
        lines.append(f'| {name} | {item["bytes"]/2**20:.2f} | {sections.get(".text",0)/2**20:.2f} | '
                     f'{sections.get(".rodata",0)/2**20:.2f} | {item["spirv_bytes"]/2**20:.2f} |')
    installed = installed_bytes(report)
    lines += ['', f'Desktop, CLI and private backend: {installed/2**20:.2f} MiB in total.']
    lines += ['', f'Identical SPIR-V in desktop and CLI: {report["shared_spirv_bytes"]/2**20:.2f} MiB per binary.']
    lines += ['', '| Workload | Median ms | Peak RSS MiB | Units/s | CER | WER |',
              '|---|---:|---:|---:|---:|---:|']
    for name, item in report['workloads'].items():
        m = item['median']
        memory = f'{m["rss_bytes"]/2**20:.1f}' if "rss_bytes" in m else "—"
        rate = m.get('cards_per_second') or m.get('cues_per_second')
        accuracy = f'{m["cer"]:.2%} | {m["wer"]:.2%}' if 'cer' in m else '— | —'
        lines.append(f'| {name} | {m["seconds"]*1000:.1f} | {memory} | '
                     f'{round(rate,2) if rate else "—"} | {accuracy} |')
    for ext, size in report['packages'].items():
        lines.append('')
        lines.append(f'{ext} package: {size/2**20:.2f} MiB')
    lines += ['', 'Baseline ' + (report['baseline'] or 'unavailable'), *report['warnings']]
    return '\n'.join(lines) + '\n'


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bin-dir', type=Path, default=Path('target/release'))
    parser.add_argument('--output', type=Path, default=Path('target/performance'))
    parser.add_argument('--baseline', type=Path)
    parser.add_argument('--strict', action='store_true', help='Fail after saving a report if a budget is exceeded')
    parser.add_argument('--package', action='append', type=Path, default=[])
    parser.add_argument('--model', type=Path)
    parser.add_argument('--samples', type=int, default=3, choices=range(1, 11))
    parser.add_argument('--profile', default='local-release')
    args = parser.parse_args()
    base = args.bin_dir.resolve()
    previous = json.loads(args.baseline.read_text()) if args.baseline else {}
    profile = [1, platform.machine(), args.profile]
    sizes, shared = binaries(base)
    report = {'profile': profile, 'samples': args.samples, 'cpu_count': os.cpu_count(),
              'revision': subprocess.check_output(['git', 'rev-parse', 'HEAD'], text=True).strip(),
              'ffmpeg': subprocess.check_output(['ffmpeg', '-version'], text=True).splitlines()[0],
              'packages': {p.suffix: p.stat().st_size for p in args.package},
              'binaries': sizes, 'shared_spirv_bytes': shared,
              'baseline': previous.get('revision') if previous.get('profile') == profile else None}
    with tempfile.TemporaryDirectory() as temp:
        report['workloads'] = workloads(base/'vesta-cli', Path(temp), args.samples, args.model)
    report['warnings'] = compare(report, previous)
    args.output.mkdir(parents=True, exist_ok=True)
    (args.output/'report.json').write_text(json.dumps(report, indent=2)+'\n')
    summary = markdown(report)
    (args.output/'summary.md').write_text(summary)
    print(summary)
    for warning in report['warnings']:
        print('::warning::' + warning)
    if args.strict and report['warnings']:
        raise SystemExit('Performance budget exceeded, inspect report.json')


if __name__ == '__main__':
    main()

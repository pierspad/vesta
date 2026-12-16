import copy
import struct
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import performance as perf


class PerformanceTests(unittest.TestCase):
    @patch.object(perf.subprocess, 'check_output')
    def test_shared_backend_counted_once_only_when_linked(self, output):
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp) / 'bin'
            base.mkdir()
            for name in ('vesta', 'vesta-cli'):
                (base / name).write_bytes(b'executable')
            library = base.parent / 'lib/vesta/libvesta-whisper.so'
            output.return_value = '[libvesta-whisper.so]'
            with self.assertRaises(FileNotFoundError):
                perf.binaries(base)
            library.parent.mkdir(parents=True)
            library.write_bytes(struct.pack('<6I', 0x07230203, 0x10500, 0, 1, 0, 0x10038))
            items, duplicate = perf.binaries(base)
            self.assertEqual(len(items), 3)
            self.assertEqual(items[library.name]['spirv_bytes'], 24)
            self.assertEqual(duplicate, 0)
            output.return_value = ''
            self.assertNotIn(library.name, perf.binaries(base)[0])

    def test_backend_introduction_included_in_regressions(self):
        base = {'profile': [1], 'workloads': {}, 'binaries': {
            'vesta': {'bytes': 100}, 'vesta-cli': {'bytes': 100}}}
        now = copy.deepcopy(base)
        now['binaries']['libvesta-whisper.so'] = {'bytes': 12}
        self.assertEqual(len(perf.compare(now, base)), 1)
        now['binaries']['vesta']['bytes'] = 88
        self.assertEqual(perf.compare(now, base), [])

    def test_ocr_metrics(self):
        text = '\n\n'.join(f'{i}\n00:00:00,000 --> 00:00:01,000\n{s}!'
                           for i, s in enumerate(perf.LINES))
        self.assertEqual(perf.errors(text), {'cer': 0, 'wer': 0})
        self.assertGreater(perf.errors(text.replace('morning', 'night'))['wer'], 0)
        with self.assertRaises(ValueError):
            perf.errors('')

    def test_regression_thresholds_and_profile_isolation(self):
        base = {'profile': [1, 'linux'], 'binaries': {'cli': {'bytes': 100}},
                'workloads': {'ocr': {'median': {'seconds': 1, 'cer': 0, 'rss_bytes': 100}}}}
        now = copy.deepcopy(base)
        self.assertEqual(perf.compare(now, base), [])
        now['binaries']['cli']['bytes'] = 106
        now['workloads']['ocr']['median'].update(seconds=1.3, cer=0.02, rss_bytes=130)
        self.assertEqual(len(perf.compare(now, base)), 4)
        now['profile'][0] = 2
        self.assertEqual(perf.compare(now, base), [])

    def test_shader_duplicates_exclude_padding_and_truncation(self):
        shader = struct.pack('<6I', 0x07230203, 0x10500, 0, 1, 0, 0x10038)
        modules = perf.shader_sizes(shader + bytes(8) + shader + shader[:-1])
        self.assertEqual(perf.shader_bytes(modules), 2*len(shader))
        self.assertEqual(perf.shader_bytes(modules & perf.shader_sizes(shader)), len(shader))


if __name__ == '__main__':
    unittest.main()

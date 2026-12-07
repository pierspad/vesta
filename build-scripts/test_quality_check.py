#!/usr/bin/env python3
"""Regression tests for pruning Cargo build output without touching source files."""
import argparse
import os
from pathlib import Path
import sys
import tempfile
import time
import unittest

from quality_check import build_commands, prune_stale_target


class PruneTargetTests(unittest.TestCase):
    def test_handles_flat_and_nested_cargo_layouts_and_retains_latest(self):
        for nested in (False, True):
            with self.subTest(nested=nested), tempfile.TemporaryDirectory() as directory:
                target = Path(directory)
                build = target / 'debug' / 'build'
                parent = build / 'example' if nested else build
                names = ['a' * 16, 'b' * 16, 'c' * 16]
                paths = [parent / (name if nested else f'example-{name}') for name in names]
                for index, path in enumerate(paths):
                    path.mkdir(parents=True)
                    (path / 'artifact').write_bytes(b'cache')
                    age = 10 * 86400 if index == 0 else 100 - index
                    os.utime(path, (time.time() - age,) * 2)
                self.assertGreater(prune_stale_target(target, 7), 0)
                self.assertFalse(paths[0].exists())
                self.assertTrue(paths[1].exists())
                self.assertTrue(paths[2].exists())
                prune_stale_target(target, 0)
                self.assertFalse(paths[1].exists())
                self.assertTrue(paths[2].exists())

    def test_keeps_symlinks_and_unrecognized_directories(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            outside = root / 'outside'
            outside.mkdir()
            (outside / 'source').write_text('keep')
            build = root / 'target' / 'debug' / 'build'
            build.mkdir(parents=True)
            (build / 'linked').symlink_to(outside, target_is_directory=True)
            (build / 'example').mkdir()
            (build / 'example' / ('a' * 16)).symlink_to(outside, target_is_directory=True)
            (build / 'example' / 'unrecognized').mkdir()
            prune_stale_target(root / 'target', 0)
            self.assertEqual((outside / 'source').read_text(), 'keep')
            self.assertTrue((build / 'linked').is_symlink())
            self.assertTrue((build / 'example' / 'unrecognized').exists())

    def test_build_commands_desktop_includes_whisper_bench_and_avoids_redundant_check_ui(self):
        out_path = Path('/tmp/example/i18n.json')
        headless_cmds = [cmd for _, cmd in build_commands(argparse.Namespace(desktop=False, browser=False, smoke=False), out_path)]
        desktop_cmds = [cmd for _, cmd in build_commands(argparse.Namespace(desktop=True, browser=False, smoke=True), out_path)]

        self.assertNotIn(['npm', 'run', 'check:ui'], headless_cmds)
        self.assertTrue(any(cmd[0] == sys.executable for cmd in headless_cmds))
        self.assertFalse(any(cmd[0] == 'python3' for cmd in desktop_cmds))
        self.assertTrue(any(str(out_path) in cmd for cmd in headless_cmds))

        headless_rust = [cmd for cmd in headless_cmds if cmd[:2] in (['cargo', 'test'], ['cargo', 'clippy'])]
        self.assertTrue(all('--exclude' in cmd and 'whisper-bench' in cmd and 'vesta' in cmd for cmd in headless_rust))

        desktop_rust = [cmd for cmd in desktop_cmds if cmd[:2] in (['cargo', 'test'], ['cargo', 'clippy'])]
        self.assertEqual(len(desktop_rust), 2)
        self.assertTrue(all('--exclude' not in cmd for cmd in desktop_rust))


if __name__ == '__main__':
    unittest.main()

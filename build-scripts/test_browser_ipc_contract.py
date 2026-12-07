#!/usr/bin/env python3
"""Unit tests for build-scripts/browser_ipc_contract.py."""
from __future__ import annotations

import json
import subprocess
import tempfile
import unittest
from pathlib import Path

from browser_ipc_contract import (
    ROOT,
    _is_test_file,
    _top_level_object_keys,
    browser_contract,
    check_all,
    check_frontend_invocations,
    check_mock_coverage,
)


class BrowserIpcContractTests(unittest.TestCase):
    def test_repo_contract_checks_pass_and_default_cli_outputs_json(self) -> None:
        contract, errors = check_all(ROOT)
        self.assertEqual(errors, [])
        self.assertIn("parse_subtitle_file", contract)
        self.assertEqual(contract["parse_subtitle_file"]["required"], ["path"])
        self.assertEqual(contract["save_subtitle_file"]["required"], ["path", "entries"])

        stdout = subprocess.check_output(
            ["python3", str(ROOT / "build-scripts/browser_ipc_contract.py")],
            cwd=ROOT,
            text=True,
        )
        parsed = json.loads(stdout)
        self.assertEqual(parsed, contract)

    def test_check_mock_coverage_detects_missing_and_unknown_handlers(self) -> None:
        contract = {
            "ping": {"required": [], "optional": []},
            "save": {"required": ["path"], "optional": []},
        }
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            mock_dir = root / "apps/vesta-gui/browser-tests"
            mock_dir.mkdir(parents=True)
            mock_file = mock_dir / "vesta-mock.mjs"

            mock_file.write_text('switch (command) { case "ping": return 1; case "ghost": return 2; }', encoding="utf-8")
            errors = check_mock_coverage(contract, root)
            self.assertTrue(any("ghost" in e for e in errors), errors)
            self.assertTrue(any("save" in e for e in errors), errors)

            mock_file.write_text('switch (command) { case "ping": return 1; case "save": return 2; }', encoding="utf-8")
            self.assertEqual(check_mock_coverage(contract, root), [])

    def test_check_frontend_invocations_validates_literal_payload_keys(self) -> None:
        contract = {
            "ping": {"required": [], "optional": ["url"]},
            "save_entry": {"required": ["path", "entries"], "optional": ["dryRun"]},
        }
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            src_dir = root / "apps/vesta-gui/src/lib"
            src_dir.mkdir(parents=True)
            ts_file = src_dir / "client.ts"

            # Valid invocations (literal, shorthand, empty args, spread skipped)
            ts_file.write_text(
                "\n".join(
                    [
                        'invokeCommand("ping");',
                        'invokeCommand<number>("ping", { url });',
                        'invokeCommand("save_entry", { path, entries: [{ id: 1 }], dryRun: false });',
                        'invokeCommand("save_entry", { ...dynamicPayload });',
                    ]
                ),
                encoding="utf-8",
            )
            self.assertEqual(check_frontend_invocations(contract, root), [])

            # Unknown key and missing required key caught
            ts_file.write_text(
                'invokeCommand("save_entry", { path: "/a", wrongKey: true });',
                encoding="utf-8",
            )
            errors = check_frontend_invocations(contract, root)
            self.assertTrue(any("unexpected key(s) ['wrongKey']" in e for e in errors), errors)
            self.assertTrue(any("missing required key(s) ['entries']" in e for e in errors), errors)

    def test_top_level_object_keys_parses_quoted_keys(self) -> None:
        keys, exact = _top_level_object_keys(' "path": "/a", \'dryRun\': false, entries: [{ "id": 1 }] ')
        self.assertTrue(exact)
        self.assertEqual(keys, ["path", "dryRun", "entries"])

        contract = {
            "save_entry": {"required": ["path", "entries"], "optional": ["dryRun"]},
        }
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            src_dir = root / "apps/vesta-gui/src/lib"
            src_dir.mkdir(parents=True)
            ts_file = src_dir / "client.ts"
            ts_file.write_text(
                'invokeCommand("save_entry", { "path": "/a", \'entries\': [], "bogus": 1 });',
                encoding="utf-8",
            )
            errors = check_frontend_invocations(contract, root)
            self.assertTrue(any("unexpected key(s) ['bogus']" in e for e in errors), errors)
            self.assertFalse(any("missing required" in e for e in errors), errors)

    def test_is_test_file_ignores_parent_test_dir_and_checks_relative_parts(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            # Parent directory itself is named "test", simulating /tmp/test/repo/...
            repo_root = Path(tmp) / "test" / "repo"
            src_root = repo_root / "apps/vesta-gui/src"
            prod_file = src_root / "lib/client.ts"
            rel_test_file = src_root / "test/helper.ts"
            prod_file.parent.mkdir(parents=True)
            rel_test_file.parent.mkdir(parents=True)

            self.assertFalse(_is_test_file(prod_file, src_root))
            self.assertTrue(_is_test_file(rel_test_file, src_root))

            prod_file.write_text('invokeCommand("missing_cmd");', encoding="utf-8")
            rel_test_file.write_text('invokeCommand("ignored_test_cmd");', encoding="utf-8")
            errors = check_frontend_invocations({}, repo_root)
            self.assertEqual(len(errors), 1)
            self.assertIn("missing_cmd", errors[0])

    def test_check_all_collects_unknown_mock_commands_without_system_exit(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            tauri_src = root / "apps/vesta-gui/src-tauri/src"
            (tauri_src / "commands").mkdir(parents=True)
            (tauri_src / "commands/ping.rs").write_text(
                "#[tauri::command]\npub fn ping() {}\n",
                encoding="utf-8",
            )
            (tauri_src / "main.rs").write_text(
                "fn main() { tauri::generate_handler![commands::ping::ping]; }\n",
                encoding="utf-8",
            )
            mock_dir = root / "apps/vesta-gui/browser-tests"
            mock_dir.mkdir(parents=True)
            (mock_dir / "vesta-mock.mjs").write_text(
                'switch (cmd) { case "ping": return 1; case "ghost": return 2; }',
                encoding="utf-8",
            )
            src_dir = root / "apps/vesta-gui/src"
            src_dir.mkdir(parents=True)
            (src_dir / "app.ts").write_text('invokeCommand("bad_cmd");', encoding="utf-8")

            contract, errors = check_all(root)
            self.assertIn("ping", contract)
            self.assertTrue(any("ghost" in e for e in errors), errors)
            self.assertTrue(any("bad_cmd" in e for e in errors), errors)


if __name__ == "__main__":
    unittest.main()

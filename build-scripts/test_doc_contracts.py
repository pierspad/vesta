#!/usr/bin/env python3
"""Unit tests for build-scripts/check_doc_contracts.py."""

from __future__ import annotations

import copy
import json
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_doc_contracts as cdc  # noqa: E402


class TestDocContracts(unittest.TestCase):
    def test_slugify_github(self) -> None:
        self.assertEqual(
            cdc.slugify_github("1. Automated Verification Gates"),
            "1-automated-verification-gates",
        )
        self.assertEqual(
            cdc.slugify_github("`vesta-flashcards` — Anki Deck & Media Generator"),
            "vesta-flashcards--anki-deck--media-generator",
        )
        self.assertEqual(
            cdc.slugify_github("Step 3: Export (`tsv` / `apkg`)"),
            "step-3-export-tsv--apkg",
        )

    def test_current_repository_contracts_pass(self) -> None:
        manifest, ctx = cdc.build_current_manifest()
        cross_errors = cdc.verify_cross_contracts(
            ctx["tauri_gui"],
            ctx["mcp"],
            ctx["cli"],
            ctx["plugins"],
            ctx["rust_apis"],
        )
        self.assertEqual(cross_errors, [])
        checked_links, link_errors = cdc.verify_markdown_links()
        self.assertGreater(checked_links, 150)
        self.assertEqual(link_errors, [])
        self.assertEqual(ctx["mcp"]["tool_count"], 24)
        self.assertEqual(len(ctx["plugins"]["widget_types"]), 26)

    def test_compare_manifests_detects_micro_and_macro_drift(self) -> None:
        manifest, _ = cdc.build_current_manifest()
        self.assertEqual(cdc.compare_manifests(manifest, manifest), [])

        mutated = copy.deepcopy(manifest)
        mutated["macro_areas"]["tauri_ipc"]["hash"] = "0000000000000000"
        mutated["macro_areas"]["tauri_ipc"]["groups"]["sync"] = "ffffffffffffffff"
        drifts = cdc.compare_manifests(manifest, mutated)
        self.assertEqual(len(drifts), 1)
        self.assertIn("Tauri IPC commands changed in groups ['sync']", drifts[0])

        mutated_rust = copy.deepcopy(manifest)
        mutated_rust["macro_areas"]["rust_libraries"]["hash"] = "1111111111111111"
        mutated_rust["macro_areas"]["rust_libraries"]["crates"]["vesta-refine"][
            "hash"
        ] = "2222222222222222"
        drifts_rust = cdc.compare_manifests(manifest, mutated_rust)
        self.assertEqual(len(drifts_rust), 1)
        self.assertIn("crate 'vesta-refine'", drifts_rust[0])
        self.assertIn("docs/modules/vesta-refine.md", drifts_rust[0])

    def test_verify_cross_contracts_detects_missing_mcp_tool_or_widget(self) -> None:
        _, ctx = cdc.build_current_manifest()
        bad_mcp = copy.deepcopy(ctx["mcp"])
        bad_mcp["tools"]["nonexistent_ghost_tool"] = "deadbeefdeadbeef"
        errors = cdc.verify_cross_contracts(
            ctx["tauri_gui"],
            bad_mcp,
            ctx["cli"],
            ctx["plugins"],
            ctx["rust_apis"],
        )
        self.assertTrue(
            any("nonexistent_ghost_tool" in e and "[MCP Docs]" in e for e in errors)
        )

    def test_rust_signature_extraction_detects_parameter_and_field_changes(self) -> None:
        code_a = """
        pub struct Config {
            pub retries: usize,
        }
        pub fn undo(&mut self) -> Option<String> {
            None
        }
        """
        code_b = """
        pub struct Config {
            pub retries: usize,
        }
        pub fn undo(&mut self, steps: usize) -> Option<String> {
            None
        }
        """
        code_c = """
        pub struct Config {
            pub retries: u64,
        }
        pub fn undo(&mut self) -> Option<String> {
            None
        }
        """
        items_a = cdc._extract_rust_public_items(code_a)
        items_b = cdc._extract_rust_public_items(code_b)
        items_c = cdc._extract_rust_public_items(code_c)
        self.assertNotEqual(cdc.sha256_json(items_a), cdc.sha256_json(items_b))
        self.assertNotEqual(cdc.sha256_json(items_a), cdc.sha256_json(items_c))

    def test_subcommand_specific_cli_flag_resolution(self) -> None:
        _, ctx = cdc.build_current_manifest()
        refine = ctx["cli"]["crates"]["vesta-refine-cli"]
        self.assertEqual(refine["subcommands"], ["ankiconnect", "edit", "enrich", "inspect"])
        refine_sub = refine["subcommand_flags"]
        self.assertIn("--input", refine_sub["inspect"])
        self.assertNotIn("--allow-partial", refine_sub["inspect"])
        self.assertIn("--allow-partial", refine_sub["enrich"])

    def test_enum_command_strips_attributes_and_comments(self) -> None:
        enum_body = r'''
    /// Doc comment starting with CapitalizedWord
    /* Block comment with BogusVariant { foo: u8 },
       Nested /* InnerBogus */ */
    #[command(long_about = r#"First line

The JSON config must contain...
[{"provider":"openai"}]
Supported conversions..."#)]
    Enrich {
        /// Input path (comment with FakeVariant).
        #[arg(short, long)]
        input: PathBuf,
        #[arg(long)]
        allow_partial: bool,
    },
    #[command(after_help = "Example:\n  ShouldNotMatch")]
    Preview(PreviewArgs),
    Models, // trailing comment with AnotherFake
'''
        struct_blocks = {
            "PreviewArgs": "\n    #[arg(long)]\n    json: bool,\n",
        }
        subcommands, subcommand_flags = cdc._parse_command_enum_variants(
            enum_body, struct_blocks, {}
        )
        self.assertEqual(subcommands, ["enrich", "preview", "models"])
        self.assertEqual(subcommand_flags["enrich"], ["--allow-partial", "--input"])
        self.assertEqual(subcommand_flags["preview"], ["--json"])
        self.assertEqual(subcommand_flags["models"], [])

    def test_multiline_shell_continuation_flag_checking(self) -> None:
        all_flags = {"--input", "--output", "--allow-partial", "--help", "--version"}
        sub_flags = {
            "inspect": {"--input", "--query", "--help", "--version"},
            "enrich": {"--input", "--output", "--allow-partial", "--help", "--version"},
        }

        valid_doc = """```sh
vesta-cli refine enrich \\
  --input deck.apkg \\
  --output deck.out.apkg \\
  --allow-partial
```
See [docs](README.md#batch---manifest) for details.
"""
        self.assertEqual(
            cdc._verify_cli_flags_in_text(
                "docs/CLI.md", valid_doc, "vesta-refine", "refine", all_flags, sub_flags
            ),
            [],
        )

        bad_flag_doc = """```sh
vesta-cli refine enrich \\
  --input deck.apkg \\
  --bogus-wrapped-flag
```
"""
        bad_errs = cdc._verify_cli_flags_in_text(
            "docs/CLI.md", bad_flag_doc, "vesta-refine", "refine", all_flags, sub_flags
        )
        self.assertEqual(len(bad_errs), 1)
        self.assertIn("--bogus-wrapped-flag", bad_errs[0])

        wrong_sub_doc = """```sh
vesta-cli refine inspect \\
  --input deck.apkg \\
  --allow-partial
```
"""
        sub_errs = cdc._verify_cli_flags_in_text(
            "docs/PLUGINS.md", wrong_sub_doc, "vesta-refine", "refine", all_flags, sub_flags
        )
        self.assertEqual(len(sub_errs), 1)
        self.assertIn("--allow-partial", sub_errs[0])

    def test_plugin_sdk_cli_scaffold_validate_and_smoke(self) -> None:
        import subprocess
        import tempfile

        sdk_path = cdc.ROOT / "docs/plugin-sdk/vesta_plugin.py"
        with tempfile.TemporaryDirectory() as tmp:
            res_init = subprocess.run(
                [sys.executable, str(sdk_path), "init", tmp, "--id", "demo-plugin", "--name", "Demo"],
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(res_init.returncode, 0, res_init.stderr)
            res_val = subprocess.run(
                [sys.executable, str(sdk_path), "validate", tmp],
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(res_val.returncode, 0, res_val.stderr)
            res_test = subprocess.run(
                [sys.executable, str(sdk_path), "test", tmp],
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(res_test.returncode, 0, res_test.stderr)

    def test_provider_catalog_schema_and_pipeline(self):
        import json
        import subprocess
        import tempfile
        sdk = cdc.ROOT / "docs/plugin-sdk"
        host = [sys.executable, str(sdk/"vesta_workflows.py")]
        for name in ("workflow", "manifest"):
            actual = subprocess.check_output([*host, "schema", name], text=True)
            self.assertEqual(json.loads(actual), json.loads((sdk/f"{name}.schema.json").read_text()))
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            subprocess.run([sys.executable, str(sdk/"vesta_plugin.py"), "init", tmp], check=True, capture_output=True)
            manifest = root/"vesta-plugin.json"
            data = json.loads(manifest.read_text())
            data["entry"] = {"command": [sys.executable, "main.py"]}
            data["providers"] = ["translate", "ocr", "transcribe"]
            manifest.write_text(json.dumps(data))
            (root/"main.py").write_text("""
from vesta_plugin import VestaPlugin
from pathlib import Path
import time
app = VestaPlugin()
@app.on_provider("ocr")
@app.on_provider("transcribe")
def media(value, options):
    return Path(value).read_text(encoding="utf-8")
@app.on_provider("translate")
def language(value, options):
    time.sleep(options.get("sleep", 0))
    return value.upper()
app.run()
""")
            listing = json.loads(subprocess.check_output([*host, "catalog", tmp]))
            self.assertEqual(listing[0]["providers"], data["providers"])
            recipe = root/"recipe.json"
            source = root/"input.txt"
            source.write_text("caffè", encoding="utf-8")
            cmd = [*host, "run", str(recipe), "--plugin", tmp, "--input", str(source)]
            step = {"plugin": data["id"], "kind": "translate"}
            for kind in ("ocr", "transcribe", "translate"):
                recipe.write_text(json.dumps({"version": 1, "steps": [dict(step, kind=kind), step]}))
                self.assertEqual(subprocess.check_output(cmd).decode(), "CAFFÈ")
            for bad in (dict(step, plugin="../other"), dict(step, kind="ocr"), dict(step, command="no")):
                recipe.write_text(json.dumps({"version": 1, "steps": [step, bad]}))
                result = subprocess.run(cmd, capture_output=True)
                self.assertNotEqual(result.returncode, 0)
                self.assertEqual(result.stdout, b"")
            recipe.write_text(json.dumps({"version": 1, "steps": [dict(step, options={"sleep": 30})]}))
            result = subprocess.run([*cmd, "--timeout", "1"], capture_output=True, timeout=8)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn(b"timed out", result.stderr)

    def test_plugin_sdk_package(self):
        import subprocess
        import tempfile
        import zipfile
        sdk = [sys.executable, str(cdc.ROOT / "docs/plugin-sdk/vesta_plugin.py")]
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            subprocess.run([*sdk, "init", tmp], check=True, capture_output=True)
            (root / ".env").write_text("private")
            for name in ("a.zip", "b.zip"):
                subprocess.run([*sdk, "package", tmp, str(root/name)], check=True)
            self.assertEqual((root/"a.zip").read_bytes(), (root/"b.zip").read_bytes())
            with zipfile.ZipFile(root/"a.zip") as archive:
                self.assertEqual(set(archive.namelist()), {"main.py", "vesta-plugin.json", "vesta_plugin.py"})
            for args in (["a.zip"], ["c.zip", "--file", "../outside"]):
                result = subprocess.run([*sdk, "package", tmp, *args], cwd=root, capture_output=True)
                self.assertNotEqual(result.returncode, 0)
            self.assertFalse((root/"c.zip").exists())

    def test_plugin_sdk_run_cli_request_and_json_parsing(self) -> None:
        import importlib.util
        import io
        import json
        from unittest import mock

        sdk_path = cdc.ROOT / "docs/plugin-sdk/vesta_plugin.py"
        spec = importlib.util.spec_from_file_location("vesta_plugin", sdk_path)
        assert spec and spec.loader
        mod = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(mod)

        plugin = mod.VestaPlugin()
        fake_stdout = io.StringIO()
        fake_stdin = io.StringIO(
            json.dumps(
                {
                    "jsonrpc": "2.0",
                    "id": 1001,
                    "result": {
                        "exitCode": 0,
                        "ok": True,
                        "stdout": '{"trackCount": 3}\n',
                        "stderr": "",
                        "truncated": False,
                    },
                }
            )
            + "\n"
        )
        with mock.patch("sys.stdout", fake_stdout), mock.patch("sys.stdin", fake_stdin):
            res = plugin.run_cli(
                "extract",
                ["--input", "/tmp/video.mkv", "--list", "--json"],
                timeout_secs=45,
                parse_json=True,
            )

        sent = json.loads(fake_stdout.getvalue().strip())
        self.assertEqual(sent["method"], "vesta.cli")
        self.assertEqual(
            sent["params"],
            {
                "command": "extract",
                "args": ["--input", "/tmp/video.mkv", "--list", "--json"],
                "timeoutSecs": 45,
            },
        )
        self.assertTrue(res["ok"])
        self.assertEqual(res["exitCode"], 0)
        self.assertEqual(res["json"], {"trackCount": 3})

    def _load_plugin_sdk(self):
        import importlib.util

        sdk_path = cdc.ROOT / "docs/plugin-sdk/vesta_plugin.py"
        spec = importlib.util.spec_from_file_location("vesta_plugin", sdk_path)
        assert spec and spec.loader
        mod = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(mod)
        return mod

    def test_plugin_sdk_new_and_updated_builders_and_validation(self) -> None:
        mod = self._load_plugin_sdk()

        card = mod.Card(
            [mod.Text("Inside card")],
            title="Results",
            subtitle="Page 1",
            icon="film",
            accent="cyan",
            id="card_results",
            visible=False,
        )
        self.assertEqual(card["type"], "card")
        self.assertEqual(card["title"], "Results")
        self.assertEqual(card["subtitle"], "Page 1")
        self.assertEqual(card["icon"], "film")
        self.assertEqual(card["accent"], "cyan")
        self.assertTrue(card["hidden"])

        pager = mod.Pagination(
            "pager",
            page=2,
            total_pages=5,
            total_items=48,
            page_size=10,
            disabled=True,
        )
        self.assertEqual(pager["type"], "pagination")
        self.assertEqual(pager["page"], 2)
        self.assertEqual(pager["totalPages"], 5)
        self.assertEqual(pager["totalItems"], 48)
        self.assertEqual(pager["pageSize"], 10)
        self.assertTrue(pager["disabled"])

        player = mod.MediaPlayer(
            "/tmp/clip.mp4",
            kind="video",
            poster="/tmp/poster.jpg",
            title="Clip",
            caption="Preview",
            loop=True,
            muted=True,
            height=320,
            id="preview_player",
        )
        self.assertEqual(player["type"], "mediaPlayer")
        self.assertEqual(player["src"], "/tmp/clip.mp4")
        self.assertEqual(player["poster"], "/tmp/poster.jpg")
        self.assertEqual(player["height"], 320)
        self.assertTrue(player["loop"])
        self.assertTrue(player["muted"])

        path_input = mod.PathInput(
            "out_dir",
            pickerType="folder",
            clearable=True,
            compact=True,
            default_dir="downloads",
        )
        self.assertEqual(path_input["type"], "pathInput")
        self.assertTrue(path_input["clearable"])
        self.assertTrue(path_input["compact"])
        self.assertEqual(path_input["defaultDir"], "downloads")

        img = mod.Image("https://example.com/p.jpg", aspect="poster", fit="cover")
        self.assertEqual(img["aspect"], "poster")
        self.assertEqual(img["fit"], "cover")

        lst = mod.ListWidget(
            [{"id": "1", "title": "Item"}],
            image_aspect="wide",
            layout="grid",
        )
        self.assertEqual(lst["imageAspect"], "wide")
        self.assertEqual(lst["layout"], "grid")

        footer = mod.Footer(
            left=[mod.Text("Status")],
            center=None,
            right=[mod.Button("btn_go", "Go")],
        )
        self.assertEqual(list(footer.keys()), ["left", "right"])

        resp = mod.Response(
            mod.Column([card, pager, player, path_input, img, lst]),
            footer=footer,
            screen="results",
            snackbar={"message": "Done", "type": "success"},
            patch_values={"query": "vesta"},
            scroll_top=True,
        )
        self.assertEqual(resp["screen"], "results")
        self.assertTrue(resp["scrollTop"])
        self.assertEqual(resp["patch"], {"values": {"query": "vesta"}})
        self.assertEqual(mod.validate_ui_response(resp), [])

        bad_resp = mod.Response(
            mod.Column([]),
            footer={"left": [{"type": "nonexistent"}], "bottom": []},
        )
        errs = mod.validate_ui_response(bad_resp)
        self.assertTrue(any("footer.left[0]" in e for e in errs))
        self.assertTrue(any("footer.bottom" in e for e in errs))

    def test_plugin_shutdown_and_granular_permissions(self):
        from unittest.mock import Mock
        mod = self._load_plugin_sdk()
        plugin = mod.VestaPlugin()
        plugin.scopes = ["vesta:cli:ocr"]
        self.assertTrue(plugin.can_run_cli("ocr"))
        self.assertFalse(plugin.can_run_cli("translate"))
        plugin.scopes = ["vesta:cli"]
        self.assertFalse(plugin.can_run_cli("mcp"))
        schema = json.loads((Path(__file__).resolve().parents[1] / "docs/plugin-sdk/manifest.schema.json").read_text())
        self.assertEqual(set(schema["properties"]["permissions"]["oneOf"][0]["items"]["enum"]), set(mod.SCOPES))
        cleanup = Mock()
        plugin.on_shutdown(cleanup)
        plugin._next_message = Mock(return_value={"method": "shutdown", "id": 7})
        plugin._reply = Mock()
        plugin.run()
        cleanup.assert_called_once_with()
        plugin._reply.assert_called_once_with(7, result={"status": "ok"})

    def test_plugin_sdk_prefix_events_initialize_context_and_state(self) -> None:
        import os
        import tempfile
        from unittest import mock

        mod = self._load_plugin_sdk()

        with tempfile.TemporaryDirectory() as tmp:
            with mock.patch.dict(
                os.environ,
                {
                    "VESTA_DATA_DIR": tmp,
                    "VESTA_DOWNLOADS_DIR": "/env/Downloads",
                    "VESTA_PLUGIN_SCOPES": "network,filesystem:downloads",
                },
                clear=False,
            ):
                plugin = mod.VestaPlugin()
                self.assertEqual(plugin.downloads_dir, "/env/Downloads")
                self.assertEqual(plugin.scopes, ["network", "filesystem:downloads"])

                # Initialize with explicit permissions + host
                plugin._apply_initialize(
                    {
                        "dataDir": tmp,
                        "settings": {"theme": "dark"},
                        "locale": "it",
                        "expertMode": True,
                        "permissions": {
                            "scopes": ["vesta:cli", "filesystem:downloads"],
                            "downloadsDir": "/host/Downloads",
                        },
                        "host": {
                            "vestaVersion": "0.2.0",
                            "platform": "linux",
                            "capabilities": ["footer", "card"],
                        },
                    }
                )
                self.assertEqual(plugin.downloads_dir, "/host/Downloads")
                self.assertEqual(plugin.scopes, ["vesta:cli", "filesystem:downloads"])
                self.assertEqual(plugin.host["vestaVersion"], "0.2.0")
                self.assertEqual(plugin.locale, "it")
                self.assertTrue(plugin.expert_mode)

                # Fallback to environment when initialize omits permissions
                plugin._apply_initialize({"dataDir": tmp, "settings": {}})
                self.assertEqual(plugin.downloads_dir, "/env/Downloads")
                self.assertEqual(plugin.scopes, ["network", "filesystem:downloads"])

            # Prefix event routing: exact > longest prefix > shorter prefix > wildcard
            calls = []

            @plugin.on_event()
            def on_any(screen, widget_id, event_type, values):
                calls.append(("any", widget_id))

            @plugin.on_event(prefix="select_")
            def on_select_prefix(screen, widget_id, event_type, values):
                calls.append(("select_", widget_id))

            @plugin.on_event(prefix="select_sub_")
            def on_select_sub_prefix(screen, widget_id, event_type, values):
                calls.append(("select_sub_", widget_id))

            @plugin.on_event("select_sub_exact")
            def on_exact(screen, widget_id, event_type, values):
                calls.append(("exact", widget_id))

            for wid in ("select_sub_exact", "select_sub_123", "select_item_9", "other"):
                h = plugin._resolve_event_handler(wid)
                assert h is not None
                h("main", wid, "click", {})

            self.assertEqual(
                calls,
                [
                    ("exact", "select_sub_exact"),
                    ("select_sub_", "select_sub_123"),
                    ("select_", "select_item_9"),
                    ("any", "other"),
                ],
            )

            # Atomic JSON persistence
            self.assertEqual(plugin.load_state(default={"count": 0}), {"count": 0})
            saved_path = plugin.save_state({"count": 42, "items": ["a", "b"]})
            self.assertTrue(os.path.isfile(saved_path))
            self.assertEqual(plugin.load_state(), {"count": 42, "items": ["a", "b"]})
            with self.assertRaises(ValueError):
                plugin.load_state("../outside.json")

    def test_strip_cfg_test_module_strips_custom_mod_name(self) -> None:
        code = (
            "pub fn public_api() -> u32 { 1 }\n"
            "#[cfg(test)]\n"
            "#[allow(dead_code)]\n"
            "mod custom_tests {\n"
            "    const BRACE_STR: &str = r#\"{ unbalanced\"#;\n"
            "    fn lifetime_helper<'a>(s: &'a str) -> &'a str { s }\n"
            "    pub fn test_only_helper() -> u32 { 2 }\n"
            "}\n"
            "pub struct AfterTestMod {\n"
            "    pub count: usize,\n"
            "}\n"
        )
        stripped = cdc._strip_cfg_test_module(code)
        items = cdc._extract_rust_public_items(stripped)
        self.assertIn("fn public_api() -> u32", items)
        self.assertIn("struct AfterTestMod {count: usize}", items)
        self.assertFalse(any("test_only_helper" in item for item in items))

    def test_update_aborts_on_cross_or_link_errors_without_writing_manifest(self) -> None:
        import contextlib
        import io
        import tempfile
        from unittest import mock

        with tempfile.TemporaryDirectory() as tmp:
            tmp_manifest = Path(tmp) / "contracts_manifest.json"
            original = '{"sentinel": true}\n'
            tmp_manifest.write_text(original, encoding="utf-8")

            with (
                mock.patch.object(cdc, "MANIFEST_PATH", tmp_manifest),
                mock.patch.object(cdc, "build_current_manifest", return_value=({"schema_version": 1, "macro_areas": {}}, {
                    "tauri_gui": {},
                    "mcp": {},
                    "cli": {},
                    "plugins": {},
                    "rust_apis": {},
                })),
                mock.patch.object(cdc, "verify_cross_contracts", return_value=["[MCP Docs] broken"]),
                mock.patch.object(cdc, "verify_markdown_links", return_value=(10, [])),
            ):
                err_buf = io.StringIO()
                with contextlib.redirect_stderr(err_buf):
                    rc = cdc.main(["--update"])
                self.assertEqual(rc, 1)
                self.assertEqual(tmp_manifest.read_text(encoding="utf-8"), original)
                self.assertIn("Refusing to update", err_buf.getvalue())

            with (
                mock.patch.object(cdc, "MANIFEST_PATH", tmp_manifest),
                mock.patch.object(cdc, "build_current_manifest", return_value=({"schema_version": 1, "macro_areas": {}}, {
                    "tauri_gui": {},
                    "mcp": {},
                    "cli": {},
                    "plugins": {},
                    "rust_apis": {},
                })),
                mock.patch.object(cdc, "verify_cross_contracts", return_value=[]),
                mock.patch.object(cdc, "verify_markdown_links", return_value=(10, ["[Broken Link] foo"])),
            ):
                err_buf = io.StringIO()
                with contextlib.redirect_stderr(err_buf):
                    rc = cdc.main(["--update"])
                self.assertEqual(rc, 1)
                self.assertEqual(tmp_manifest.read_text(encoding="utf-8"), original)


if __name__ == "__main__":
    unittest.main()

#!/usr/bin/env python3
"""Unit tests for build-scripts/generate_scorecard.py, scorecard_db.py, and repository scorecard TOMLs."""

from __future__ import annotations

import contextlib
import io
import json
import os
import pathlib
import shutil
import stat
import tempfile
import unittest

import generate_scorecard as gs
from generate_scorecard import compute_metrics, load_and_validate, main, render_scorecard_md
import scorecard_db as sdb

REPO_ROOT = pathlib.Path(__file__).resolve().parents[1]


def _write_sample_bugs(
    scorecard_dir: pathlib.Path,
    entries: list[dict[str, Any]],
) -> None:
    content = sdb._serialize_toml(
        "bugs",
        {"schema_version": 1, "last_updated": "2026-11-23"},
        entries,
    )
    (scorecard_dir / "bugs.toml").write_text(content, encoding="utf-8")


def _write_sample_perf(
    scorecard_dir: pathlib.Path,
    entries: list[dict[str, Any]],
) -> None:
    content = sdb._serialize_toml(
        "performance",
        {"schema_version": 1, "last_updated": "2026-11-23"},
        entries,
    )
    (scorecard_dir / "performance.toml").write_text(content, encoding="utf-8")


def _reset_optional_catalogs(scorecard_dir: pathlib.Path) -> None:
    _write_sample_bugs(scorecard_dir, [])
    _write_sample_perf(scorecard_dir, [])
    for fname in ("milestones.toml", "roadmap.toml", "tech_debt.toml", "audit_log.jsonl"):
        (scorecard_dir / fname).unlink(missing_ok=True)


class ScorecardTests(unittest.TestCase):
    def test_repo_scorecard_tomls_are_valid_and_complete(self) -> None:
        parsed, errors = load_and_validate(REPO_ROOT)
        self.assertEqual(errors, [])
        self.assertEqual(len(parsed["features"]["item"]), 50)
        self.assertGreaterEqual(len(parsed["reliability"]["item"]), 10)
        self.assertIsInstance(parsed["performance"]["item"], list)
        self.assertIsInstance(parsed["bugs"]["item"], list)

    def test_empty_features_or_reliability_is_rejected(self) -> None:
        for fname in ("features.toml", "reliability.toml"):
            with tempfile.TemporaryDirectory() as tmp:
                root = pathlib.Path(tmp)
                shutil.copytree(REPO_ROOT / "scorecard", root / "scorecard")
                (root / "scorecard" / fname).write_text(
                    'schema_version = 1\nlast_updated = "2026-11-23"\nitem = []\n',
                    encoding="utf-8",
                )
                _, errors = load_and_validate(root)
                self.assertTrue(
                    any(f"{fname}: must define non-empty [[item]] entries" in e for e in errors),
                    errors,
                )

    def test_duplicate_audit_ref_is_rejected(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            shutil.copytree(REPO_ROOT / "scorecard", root / "scorecard")
            _write_sample_bugs(
                root / "scorecard",
                [
                    {
                        "id": "AUDIT-001",
                        "audit_ref": "#8.1",
                        "area": "plugins",
                        "severity": "high",
                        "category": "security",
                        "status": "open",
                        "target": "apps/vesta-gui/src-tauri/src/plugins/mod.rs:1",
                        "summary": "First sample bug",
                        "resolution": "",
                    },
                    {
                        "id": "AUDIT-002",
                        "audit_ref": "#8.1",
                        "area": "media_security",
                        "severity": "high",
                        "category": "security",
                        "status": "open",
                        "target": "apps/vesta-gui/src-tauri/src/media_stream.rs:1",
                        "summary": "Duplicate audit_ref sample bug",
                        "resolution": "",
                    },
                ],
            )
            _, errors = load_and_validate(root)
            self.assertTrue(any("duplicate audit_ref '#8.1'" in e for e in errors), errors)

    def test_fixed_bug_requires_resolution(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            shutil.copytree(REPO_ROOT / "scorecard", root / "scorecard")
            _write_sample_bugs(
                root / "scorecard",
                [
                    {
                        "id": "AUDIT-001",
                        "audit_ref": "#8.1",
                        "area": "plugins",
                        "severity": "high",
                        "category": "bug",
                        "status": "fixed",
                        "target": "apps/vesta-gui/src-tauri/src/plugins/mod.rs:1",
                        "summary": "Fixed item missing resolution",
                        "resolution": "",
                    }
                ],
            )
            _, errors = load_and_validate(root)
            self.assertTrue(any("requires non-empty 'resolution'" in e for e in errors), errors)

    def test_metrics_scan_and_render_smoke(self) -> None:
        parsed, errors = load_and_validate(REPO_ROOT)
        self.assertEqual(errors, [])
        metrics = compute_metrics(REPO_ROOT)
        self.assertEqual(metrics.workspace_crates, 24)
        self.assertEqual(metrics.ipc_total, 109)
        self.assertEqual(metrics.mcp_tools, 24)
        self.assertEqual(metrics.plugin_widgets, 26)
        self.assertEqual(metrics.locales, 15)
        md = render_scorecard_md(parsed, metrics)
        self.assertIn("# Vesta Feature Scorecard & Audit Dashboard", md)
        self.assertNotIn("AUDIT_LOG.md", md)
        self.assertNotIn("106 Verified Stage-1 Findings", md)
        self.assertNotIn("98-item", md)
        self.assertIn("excluding `N/A`", md)
        open_bugs = [b for b in parsed["bugs"]["item"] if b["status"] != "fixed"]
        open_perf = [p for p in parsed["performance"]["item"] if p["status"] != "fixed"]
        if not open_bugs:
            self.assertIn("_No open bugs._", md)
        if not open_perf:
            self.assertIn("_No open performance optimizations queued._", md)

    def test_render_active_findings_fixture(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            shutil.copytree(REPO_ROOT / "scorecard", root / "scorecard")
            _write_sample_bugs(
                root / "scorecard",
                [
                    {
                        "id": "AUDIT-001",
                        "audit_ref": "#99.1",
                        "area": "cli_mcp",
                        "severity": "high",
                        "category": "bug",
                        "status": "open",
                        "target": "cli/vesta-cli/src/lib.rs:1",
                        "summary": "Active bug fixture for markdown rendering",
                        "resolution": "",
                    }
                ],
            )
            _write_sample_perf(
                root / "scorecard",
                [
                    {
                        "id": "PERF-001",
                        "audit_ref": "#99.2",
                        "area": "extract",
                        "severity": "medium",
                        "status": "in_progress",
                        "target": "lib/vesta-ocr/src/bitmap.rs:1",
                        "summary": "Active performance fixture for markdown rendering",
                        "impact": "Reduces cue decoding latency",
                        "fix_plan": "Batch ffmpeg probe calls",
                        "verification": "Pending benchmark",
                    }
                ],
            )
            parsed, errors = load_and_validate(root)
            self.assertEqual(errors, [])
            metrics = compute_metrics(REPO_ROOT)
            md = render_scorecard_md(parsed, metrics)
            self.assertIn("## Open Findings", md)
            self.assertIn("## Performance Tracker", md)
            self.assertIn("`AUDIT-001`", md)
            self.assertIn("`PERF-001`", md)
            self.assertNotIn("_No open bugs._", md)
            self.assertNotIn("_No open performance optimizations queued._", md)

    def test_check_detects_stale_markdown(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            shutil.copytree(REPO_ROOT / "scorecard", root / "scorecard")
            (root / "docs").mkdir(parents=True)
            (root / "docs/SCORECARD.md").write_text("# stale\n", encoding="utf-8")
            rc = main(["--check", "--repo-root", str(root)])
            self.assertEqual(rc, 1)

    def test_sqlite_sync_and_queries(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            shutil.copytree(REPO_ROOT / "scorecard", root / "scorecard")
            _reset_optional_catalogs(root / "scorecard")
            (root / "scorecard" / "scorecard.db").unlink(missing_ok=True)
            shutil.rmtree(root / "scorecard" / ".cache", ignore_errors=True)

            def run_cli(*argv: str) -> tuple[int, str, str]:
                out_buf, err_buf = io.StringIO(), io.StringIO()
                with contextlib.redirect_stdout(out_buf), contextlib.redirect_stderr(err_buf):
                    code = sdb.main([*argv, "--repo-root", str(root)])
                return code, out_buf.getvalue(), err_buf.getvalue()

            rc, out, _ = run_cli("sync", "--json")
            self.assertEqual(rc, 0)
            sync_payload = json.loads(out)
            self.assertEqual(sync_payload["counts"]["features"], 50)
            self.assertEqual(sync_payload["counts"]["bugs"], 0)
            self.assertEqual(sync_payload["counts"]["performance"], 0)
            self.assertTrue(sync_payload["audit_wave"])

            rc, _, _ = run_cli("check", "--json")
            self.assertEqual(rc, 0)

            rc, out, _ = run_cli("summary", "--json")
            self.assertEqual(rc, 0)
            summary = json.loads(out)
            self.assertEqual(summary["bugs_by_status"], {})
            self.assertEqual(summary["performance_by_status"], {})

            rc, out, _ = run_cli("open", "--json")
            self.assertEqual(rc, 0)
            self.assertEqual(json.loads(out), [])

            rc, out, _ = run_cli("gaps", "--dim", "playwright", "--json")
            self.assertEqual(rc, 0)
            self.assertEqual(json.loads(out), [])

            rc, out, _ = run_cli("gaps", "--dim", "mcp", "--json")
            self.assertEqual(rc, 0)
            self.assertEqual(json.loads(out), [])

            rc, out, _ = run_cli("gaps", "--dim", "smoke", "--json")
            self.assertEqual(rc, 0)
            self.assertEqual(json.loads(out), [])

            rc, out, _ = run_cli("show", "FC-01", "--json")
            self.assertEqual(rc, 0)
            shown = json.loads(out)
            self.assertEqual(shown["table"], "features")
            self.assertEqual(shown["item"]["id"], "FC-01")

            rc, _, _ = run_cli("show", "AUDIT-001", "--json")
            self.assertNotEqual(rc, 0)

            rc, out, _ = run_cli("query", "SELECT id FROM bugs WHERE status != 'fixed'", "--json")
            self.assertEqual(rc, 0)
            self.assertEqual(json.loads(out), [])

            rc, _, err = run_cli("query", "DELETE FROM bugs")
            self.assertNotEqual(rc, 0)
            self.assertTrue(err.strip())
            rc, out, _ = run_cli("query", "SELECT COUNT(*) AS cnt FROM bugs", "--json")
            self.assertEqual(rc, 0)
            self.assertEqual(json.loads(out), [{"cnt": 0}])

            # Touching TOML mtimes after checkout without content changes must not rewrite scorecard.db.
            db_path = root / "scorecard" / "scorecard.db"
            before_stat = db_path.stat()
            features_toml = root / "scorecard" / "features.toml"
            os.utime(features_toml, (before_stat.st_atime, before_stat.st_mtime + 10.0))
            rc, _, _ = run_cli("summary", "--json")
            self.assertEqual(rc, 0)
            after_stat = db_path.stat()
            self.assertEqual(after_stat.st_ino, before_stat.st_ino)
            self.assertEqual(after_stat.st_mtime_ns, before_stat.st_mtime_ns)

            # Mutating TOML without syncing must fail `check`.
            text = features_toml.read_text(encoding="utf-8")
            features_toml.write_text(text.replace('notes = "', 'notes = "Changed: ', 1), encoding="utf-8")
            rc, _, _ = run_cli("check", "--json")
            self.assertEqual(rc, 1)

    def test_sqlite_mutations_roundtrip_toml_and_markdown(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            shutil.copytree(REPO_ROOT / "scorecard", root / "scorecard")
            _reset_optional_catalogs(root / "scorecard")
            (root / "scorecard" / "scorecard.db").unlink(missing_ok=True)
            shutil.rmtree(root / "scorecard" / ".cache", ignore_errors=True)
            (root / "docs").mkdir(parents=True)

            # Adding first bug to empty bugs.toml must auto-assign AUDIT-001.
            rc = sdb.main(
                [
                    "add-bug",
                    "--audit-ref",
                    "#99.1",
                    "--area",
                    "cli_mcp",
                    "--severity",
                    "high",
                    "--category",
                    "bug",
                    "--target",
                    "cli/vesta-cli/src/lib.rs:1",
                    "--summary",
                    "Initial synthetic open bug",
                    "--repo-root",
                    str(root),
                ]
            )
            self.assertEqual(rc, 0)
            md_after_first = (root / "docs/SCORECARD.md").read_text(encoding="utf-8")
            self.assertIn("`AUDIT-001`", md_after_first)
            self.assertNotIn("_No open bugs._", md_after_first)

            rc = sdb.main(
                [
                    "update-bug",
                    "AUDIT-001",
                    "--status",
                    "fixed",
                    "--resolution",
                    'Verified CLI & MCP parity with quotes "ok" and slash \\ line1',
                    "--repo-root",
                    str(root),
                ]
            )
            self.assertEqual(rc, 0)
            md_after_fix = (root / "docs/SCORECARD.md").read_text(encoding="utf-8")
            self.assertIn("_No open bugs._", md_after_fix)

            rc = sdb.main(
                [
                    "update-feature",
                    "FC-02",
                    "--playwright",
                    "yes",
                    "--notes",
                    "Added full series Playwright coverage",
                    "--repo-root",
                    str(root),
                ]
            )
            self.assertEqual(rc, 0)

            rc = sdb.main(
                [
                    "add-bug",
                    "--audit-ref",
                    "#99.2",
                    "--area",
                    "cli_mcp",
                    "--severity",
                    "low",
                    "--category",
                    "test_gap",
                    "--target",
                    "cli/vesta-cli/src/lib.rs:2",
                    "--summary",
                    "Synthetic follow-up test item",
                    "--repo-root",
                    str(root),
                ]
            )
            self.assertEqual(rc, 0)

            # Also exercise update-perf roundtrip on a sample performance item.
            _write_sample_perf(
                root / "scorecard",
                [
                    {
                        "id": "PERF-001",
                        "audit_ref": "#99.3",
                        "area": "extract",
                        "severity": "medium",
                        "status": "open",
                        "target": "lib/vesta-ocr/src/bitmap.rs:1",
                        "summary": "Sample performance item",
                        "impact": "Faster OCR",
                        "fix_plan": "Batch frames",
                        "verification": "Pending",
                    }
                ],
            )
            rc = sdb.main(
                [
                    "update-perf",
                    "PERF-001",
                    "--status",
                    "fixed",
                    "--verification",
                    "Verified via unit benchmark",
                    "--repo-root",
                    str(root),
                ]
            )
            self.assertEqual(rc, 0)

            parsed, errors = load_and_validate(root)
            self.assertEqual(errors, [])
            self.assertEqual(len(parsed["bugs"]["item"]), 2)
            audit_01 = next(b for b in parsed["bugs"]["item"] if b["id"] == "AUDIT-001")
            self.assertEqual(audit_01["status"], "fixed")
            self.assertIn('"ok"', audit_01["resolution"])
            fc_02 = next(f for f in parsed["features"]["item"] if f["id"] == "FC-02")
            self.assertEqual(fc_02["playwright"], "yes")

            out_buf = io.StringIO()
            with contextlib.redirect_stdout(out_buf):
                rc = sdb.main(
                    ["open", "--json", "--repo-root", str(root)]
                )
            self.assertEqual(rc, 0)
            open_rows = json.loads(out_buf.getvalue())
            self.assertEqual([r["id"] for r in open_rows], ["AUDIT-002"])

            out_buf = io.StringIO()
            with contextlib.redirect_stdout(out_buf):
                rc = sdb.main(
                    ["show", "AUDIT-001", "--json", "--repo-root", str(root)]
                )
            self.assertEqual(rc, 0)
            self.assertEqual(json.loads(out_buf.getvalue())["item"]["status"], "fixed")

            out_buf = io.StringIO()
            with contextlib.redirect_stdout(out_buf):
                rc = sdb.main(
                    ["query", "SELECT id, status FROM bugs WHERE id = 'AUDIT-002'", "--json", "--repo-root", str(root)]
                )
            self.assertEqual(rc, 0)
            self.assertEqual(json.loads(out_buf.getvalue()), [{"id": "AUDIT-002", "status": "open"}])

            self.assertEqual(gs.main(["--check", "--repo-root", str(root)]), 0)

    def test_impact_mapping_and_invalid_feature_rejection(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            shutil.copytree(REPO_ROOT / "scorecard", root / "scorecard")
            (root / "scorecard" / "scorecard.db").unlink(missing_ok=True)
            shutil.rmtree(root / "scorecard" / ".cache", ignore_errors=True)

            out_buf = io.StringIO()
            with contextlib.redirect_stdout(out_buf):
                rc = sdb.main([
                    "impact",
                    "--files",
                    "lib/vesta-sync/src/matching.rs",
                    "apps/vesta-gui/src/lib/tabs/AlignTab.svelte",
                    "--strict-verified",
                    "--json",
                    "--repo-root",
                    str(root),
                ])
            self.assertEqual(rc, 0)
            payload = json.loads(out_buf.getvalue())
            impacted_ids = {f["id"] for f in payload["impacted_features"]}
            self.assertTrue({"SY-01", "SY-02", "SY-03"} <= impacted_ids)
            self.assertGreaterEqual(payload["verified_count"], 1)
            self.assertIn("vesta-sync", payload["rust_crates"])
            self.assertIn("workflows.spec.mjs", payload["playwright_specs"])

            # Invalid feature ID in impact_map.toml must fail check.
            impact_toml = root / "scorecard" / "impact_map.toml"
            text = impact_toml.read_text(encoding="utf-8")
            impact_toml.write_text(text.replace('"SY-03"', '"NOPE-99"', 1), encoding="utf-8")
            err_buf = io.StringIO()
            with contextlib.redirect_stderr(err_buf):
                rc = sdb.main(["check", "--repo-root", str(root)])
            self.assertEqual(rc, 1)
            self.assertIn("NOPE-99", err_buf.getvalue())

    def test_v3_triage_roadmap_debt_audit_and_search(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            shutil.copytree(REPO_ROOT / "scorecard", root / "scorecard")
            _reset_optional_catalogs(root / "scorecard")
            (root / "scorecard" / "scorecard.db").unlink(missing_ok=True)
            (root / "docs").mkdir(parents=True)

            def run_cli(*argv: str) -> tuple[int, str, str]:
                out_buf, err_buf = io.StringIO(), io.StringIO()
                with contextlib.redirect_stdout(out_buf), contextlib.redirect_stderr(err_buf):
                    code = sdb.main([*argv, "--repo-root", str(root)])
                return code, out_buf.getvalue(), err_buf.getvalue()

            rc, _, err = run_cli(
                "add-milestone",
                "--id",
                "WAVE-4",
                "--title",
                "Wave 4 Hardening",
                "--kind",
                "audit_wave",
                "--status",
                "active",
                "--target-release",
                "v1.4.0",
            )
            self.assertEqual(rc, 0, err)

            # Bugs without audit_ref are allowed in v3 and appear in triage queue.
            rc, out, err = run_cli(
                "add-bug",
                "--area",
                "autosync",
                "--severity",
                "critical",
                "--category",
                "bug",
                "--priority",
                "P0",
                "--feature-id",
                "AS-01",
                "--target",
                "lib/vesta-autosync/src/normalization.rs:68",
                "--summary",
                "CJK lines tokenized as single token",
                "--affected-file",
                "lib/vesta-autosync/src/normalization.rs",
                "--json",
            )
            self.assertEqual(rc, 0, err)
            bug_obj = json.loads(out)
            self.assertEqual(bug_obj["id"], "AUDIT-001")
            self.assertEqual(bug_obj["triage_state"], "new")

            rc, out, _ = run_cli("triage", "--json")
            self.assertEqual(rc, 0)
            triage_rows = json.loads(out)
            self.assertEqual([r["id"] for r in triage_rows], ["AUDIT-001"])
            self.assertIn("repro", triage_rows[0]["missing_triage_fields"])

            rc, _, err = run_cli(
                "update-bug",
                "AUDIT-001",
                "--triage-state",
                "confirmed",
                "--repro-steps",
                "Run autosync on Japanese SRT",
                "--root-cause",
                "split_whitespace drops CJK",
            )
            self.assertEqual(rc, 0, err)
            rc, out, _ = run_cli("triage", "--json")
            self.assertEqual(json.loads(out), [])

            rc, _, err = run_cli(
                "add-perf",
                "--area",
                "extract",
                "--severity",
                "high",
                "--priority",
                "P1",
                "--feature-id",
                "EX-04",
                "--target",
                "lib/vesta-ocr/src/local.rs:950",
                "--summary",
                "Avoid cloning F32 tensors in eval_binary",
                "--impact",
                "Halves ONNX allocations",
                "--fix-plan",
                "Use Cow slices",
                "--baseline-metric",
                "2 clones/op",
                "--target-metric",
                "0 clones/op",
            )
            self.assertEqual(rc, 0, err)

            rc, _, err = run_cli(
                "add-roadmap",
                "--area",
                "plugins",
                "--title",
                "Plugin permission prompt UX",
                "--priority",
                "P1",
                "--effort",
                "M",
                "--milestone-id",
                "WAVE-4",
            )
            self.assertEqual(rc, 0, err)
            rc, _, err = run_cli(
                "add-roadmap",
                "--area",
                "plugins",
                "--title",
                "Plugin scoped capabilities v2",
                "--priority",
                "P2",
                "--milestone-id",
                "WAVE-4",
                "--depends-on",
                "RM-001",
            )
            self.assertEqual(rc, 0, err)
            # Cycle in depends_on must be rejected cleanly.
            rc, _, err = run_cli("update-roadmap", "RM-001", "--depends-on", "RM-002")
            self.assertNotEqual(rc, 0)
            self.assertIn("cycle", err)

            rc, out, _ = run_cli("roadmap", "--blocked", "--json")
            self.assertEqual(rc, 0)
            self.assertEqual([r["id"] for r in json.loads(out)], ["RM-002"])

            rc, _, err = run_cli(
                "add-debt",
                "--area",
                "gui_settings_i18n",
                "--kind",
                "refactor",
                "--severity",
                "medium",
                "--priority",
                "P2",
                "--effort",
                "L",
                "--target",
                "apps/vesta-gui/src/lib/components/PluginRenderer.svelte",
                "--summary",
                "Decompose monolithic PluginRenderer component",
            )
            self.assertEqual(rc, 0, err)

            rc, _, err = run_cli(
                "add-audit",
                "--milestone-id",
                "WAVE-4",
                "--scope",
                "full-gate",
                "--outcome",
                "pass",
                "--gate",
                "cargo-clippy",
                "--capture-metrics",
                "--summary",
                "Wave 4 baseline verification",
            )
            self.assertEqual(rc, 0, err)

            rc, out, _ = run_cli("brief", "--json")
            self.assertEqual(rc, 0)
            brief = json.loads(out)
            self.assertEqual(brief["open_work_counts"]["bug"], 1)
            self.assertEqual(brief["open_work_counts"]["perf"], 1)
            self.assertEqual(brief["open_work_counts"]["debt"], 1)
            self.assertEqual(brief["open_work_counts"]["roadmap"], 1)  # RM-002 is blocked
            self.assertEqual(brief["next_actions"][0]["id"], "AUDIT-001")

            rc, out, _ = run_cli("next", "--limit", "3", "--json")
            self.assertEqual(rc, 0)
            self.assertEqual([r["id"] for r in json.loads(out)], ["AUDIT-001", "PERF-001", "RM-001"])

            rc, out, _ = run_cli("search", "Japanese", "--json")
            self.assertEqual(rc, 0)
            self.assertTrue(any(r["id"] == "AUDIT-001" for r in json.loads(out)))

            rc, out, _ = run_cli("show", "AS-01", "--json")
            self.assertEqual(rc, 0)
            shown = json.loads(out)
            self.assertIn("IMP-AUTOSYNC", shown["linked"]["impact_rules"])
            self.assertIn("AUDIT-001", shown["linked"]["open_bugs"])

            rc, out, _ = run_cli("history", "--json")
            self.assertEqual(rc, 0)
            self.assertEqual(len(json.loads(out)), 1)

            rc, _, err = run_cli("promote-roadmap", "RM-001", "--feature-id", "PL-01")
            self.assertEqual(rc, 0, err)

            # Unsynced mutation to roadmap.toml must fail `check`.
            rm_path = root / "scorecard" / "roadmap.toml"
            rm_path.write_text(rm_path.read_text(encoding="utf-8").replace("Plugin scoped", "Plugin v2"), encoding="utf-8")
            rc, _, _ = run_cli("check", "--json")
            self.assertEqual(rc, 1)

            rc, _, _ = run_cli("sync", "--json")
            self.assertEqual(rc, 0)
            rc, _, _ = run_cli("check", "--json")
            self.assertEqual(rc, 0)

    def test_production_slice_keeps_mid_file_cfg_test_helpers(self) -> None:
        src = (
            "pub struct Cache {\n"
            "    #[cfg(test)]\n"
            "    parse_count: usize,\n"
            "}\n"
            "impl Cache {\n"
            "    #[cfg(test)]\n"
            "    pub(crate) fn vocab(&self) -> usize {\n"
            "        self.parse_count\n"
            "    }\n"
            "}\n"
            "pub fn prod_fn() -> usize { 42 }\n"
            "#[cfg(test)]\n"
            "#[allow(dead_code)]\n"
            "mod custom_tests {\n"
            "    #[test]\n"
            "    fn it_works() { panic!(\"ok\"); }\n"
            "}\n"
        )
        sliced = gs._production_slice(src)
        self.assertIn("pub fn prod_fn()", sliced)
        self.assertIn("parse_count: usize", sliced)
        self.assertNotIn("mod custom_tests", sliced)
        self.assertNotIn("panic!", sliced)

    def test_atomic_write_text_sets_0644_mode(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            target = pathlib.Path(tmp) / "sample.toml"
            sdb._atomic_write_text(target, "schema_version = 1\n")
            self.assertEqual(stat.S_IMODE(target.stat().st_mode), 0o644)

    def test_optional_catalog_deletion_triggers_rebuild(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            shutil.copytree(REPO_ROOT / "scorecard", root / "scorecard")
            _reset_optional_catalogs(root / "scorecard")
            (root / "scorecard" / "scorecard.db").unlink(missing_ok=True)
            (root / "docs").mkdir(parents=True)

            self.assertEqual(
                sdb.main(["add-milestone", "--id", "M1", "--title", "M1", "--kind", "release", "--status", "active", "--repo-root", str(root)]),
                0,
            )
            db_path = root / "scorecard" / "scorecard.db"
            # Delete optional catalog while keeping remaining TOMLs older than DB.
            future = db_path.stat().st_mtime + 10.0
            os.utime(db_path, (future, future))
            (root / "scorecard" / "milestones.toml").unlink()
            self.assertTrue(sdb._needs_rebuild(root, db_path))
            sdb.ensure_db(root)
            with sdb._connect_ro(db_path) as conn:
                self.assertEqual(conn.execute("SELECT COUNT(*) FROM milestones").fetchone()[0], 0)

    def test_roadmap_milestone_validation_without_milestones_and_dropped_rendering(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            shutil.copytree(REPO_ROOT / "scorecard", root / "scorecard")
            _reset_optional_catalogs(root / "scorecard")

            (root / "scorecard" / "roadmap.toml").write_text(
                "\n".join(
                    [
                        "schema_version = 1",
                        'last_updated = "2026-12-06"',
                        "",
                        "[[item]]",
                        'id = "RM-001"',
                        'area = "plugins"',
                        'title = "Bogus milestone ref"',
                        'status = "planned"',
                        'priority = "P2"',
                        'milestone_id = "DOES-NOT-EXIST"',
                    ]
                )
                + "\n",
                encoding="utf-8",
            )
            _, errors = load_and_validate(root)
            self.assertTrue(any("unknown milestone_id 'DOES-NOT-EXIST'" in e for e in errors), errors)

            (root / "scorecard" / "roadmap.toml").write_text(
                "\n".join(
                    [
                        "schema_version = 1",
                        'last_updated = "2026-12-06"',
                        "",
                        "[[item]]",
                        'id = "RM-001"',
                        'area = "plugins"',
                        'title = "Shipped item"',
                        'status = "shipped"',
                        'priority = "P2"',
                        "",
                        "[[item]]",
                        'id = "RM-002"',
                        'area = "plugins"',
                        'title = "Dropped item"',
                        'status = "dropped"',
                        'priority = "P2"',
                    ]
                )
                + "\n",
                encoding="utf-8",
            )
            parsed, errors = load_and_validate(root)
            self.assertEqual(errors, [])
            md = render_scorecard_md(parsed, compute_metrics(REPO_ROOT))
            self.assertNotIn("All 1 roadmap items shipped.", md)
            self.assertIn("1 shipped, 1 dropped", md)


if __name__ == "__main__":
    unittest.main()

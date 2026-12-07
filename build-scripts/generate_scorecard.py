#!/usr/bin/env python3
"""Validate scorecard catalogs (`scorecard/*.toml`, `audit_log.jsonl`), scan live codebase metrics, and render `docs/SCORECARD.md`."""

from __future__ import annotations

import argparse
import dataclasses
import json
import pathlib
import re
import sys
import tomllib
from typing import Any

AREA_LABELS: dict[str, str] = {
    "flashcards": "Flashcards & APKG/TSV",
    "extract": "Extract & OCR",
    "transcribe": "Transcribe & VAD",
    "translate": "Translate (LLM)",
    "sync": "Sync & Align",
    "autosync": "Auto-Sync",
    "refine": "Refine & AnkiConnect",
    "plugins": "Plugins & Experimental",
    "gui_settings_i18n": "GUI, Settings & i18n",
    "media_security": "Media Server, Net & Tools",
    "cli_mcp": "CLI & MCP",
    "quality_ci": "Quality Gates, Docs & CI",
}

COVERAGE_VALUES = {"yes", "partial", "no", "na"}
AUDIT_STATUS_VALUES = {"verified", "partial", "issues_found", "unaudited"}
RELIABILITY_STATUS_VALUES = {"pass", "partial", "fail"}
SEVERITY_VALUES = {"critical", "high", "medium", "low"}
WORK_STATUS_VALUES = {"open", "in_progress", "fixed", "deferred"}
BUG_CATEGORY_VALUES = {"security", "panic", "bug", "doc_drift", "test_gap"}

PRIORITY_VALUES = {"P0", "P1", "P2", "P3"}
TRIAGE_STATE_VALUES = {"new", "triaged", "confirmed", "needs_info", "duplicate", "wontfix"}
MILESTONE_KIND_VALUES = {"release", "audit_wave", "initiative"}
MILESTONE_STATUS_VALUES = {"planned", "active", "completed", "cancelled"}
ROADMAP_STATUS_VALUES = {"proposed", "planned", "in_progress", "blocked", "shipped", "dropped"}
EFFORT_VALUES = {"XS", "S", "M", "L", "XL"}
TECH_DEBT_KIND_VALUES = {"refactor", "architecture", "perf", "test_infra", "dependency", "docs", "dx"}
TECH_DEBT_STATUS_VALUES = {"open", "in_progress", "fixed", "deferred", "wontfix"}
AUDIT_OUTCOME_VALUES = {"pass", "partial", "fail"}

DATE_RE = re.compile(r"^\d{4}-\d{2}-\d{2}$")
BLOCK_COMMENT_RE = re.compile(r"/\*.*?\*/", re.S)
LINE_COMMENT_RE = re.compile(r"//[^\n]*")
STRING_LITERAL_RE = re.compile(r'"(?:\\.|[^"\\])*"')
CFG_TEST_RE = re.compile(
    r"^\s*#\s*\[\s*cfg\s*\(\s*test\s*\)\s*\](?:\s*(?:#\s*\[[^\]]*\]|//[^\n]*))*\s*(?:pub(?:\s*\([^)]*\))?\s+)?mod\s+[a-zA-Z_][a-zA-Z0-9_]*\b",
    re.M,
)
RUST_TEST_ATTR_RE = re.compile(r"#\s*\[\s*(?:tokio::)?test(?:\s*\([^\]]*\))?\s*\]")


@dataclasses.dataclass(frozen=True)
class CodebaseMetrics:
    workspace_crates: int
    rust_prod_loc: int
    rust_tests: int
    prod_unwrap: int
    prod_expect: int
    prod_panic: int
    prod_unsafe: int
    ipc_total: int
    ipc_mocked: int
    ipc_spec_referenced: int
    mcp_tools: int
    cli_workflows: int
    plugin_widgets: int
    locales: int
    vitest_files: int
    vitest_cases: int
    playwright_files: int
    playwright_test_decls: int


def _strip_comments_and_strings(src: str) -> str:
    cleaned = BLOCK_COMMENT_RE.sub(" ", src)
    cleaned = LINE_COMMENT_RE.sub("", cleaned)
    return STRING_LITERAL_RE.sub('""', cleaned)


def _production_slice(src: str) -> str:
    """Return Rust source up to the inline `#[cfg(test)]` module boundary."""
    match = CFG_TEST_RE.search(src)
    return src[: match.start()] if match else src


def _is_rust_test_path(rel_path: pathlib.Path) -> bool:
    parts = rel_path.parts
    if any(part in {"tests", "benches", "examples", "target"} for part in parts):
        return True
    name = rel_path.name
    return "test" in name and name.endswith(".rs")


def _extract_ipc_commands(main_rs: pathlib.Path) -> list[str]:
    if not main_rs.exists():
        return []
    text = main_rs.read_text(encoding="utf-8")
    match = re.search(r"tauri::generate_handler!\[(.*?)\]", text, re.S)
    if not match:
        return []
    seen: set[str] = set()
    ordered: list[str] = []
    for token in re.findall(r"[a-zA-Z0-9_:]+", match.group(1)):
        cmd = token.split("::")[-1].strip()
        if cmd and cmd not in seen:
            seen.add(cmd)
            ordered.append(cmd)
    return ordered


def _extract_mocked_commands(mock_js: pathlib.Path) -> set[str]:
    if not mock_js.exists():
        return set()
    text = mock_js.read_text(encoding="utf-8")
    found = set(re.findall(r"""case\s+['"]([a-z0-9_]+)['"]\s*:""", text))
    found |= set(re.findall(r"""cmd\s*===\s*['"]([a-z0-9_]+)['"]""", text))
    return found


def compute_metrics(repo_root: pathlib.Path) -> CodebaseMetrics:
    """Scan workspace source and test files for reproducible health metrics."""
    cargo_toml = repo_root / "Cargo.toml"
    crates = 0
    if cargo_toml.exists():
        ws = tomllib.loads(cargo_toml.read_text(encoding="utf-8"))
        for pattern in ws.get("workspace", {}).get("members", []):
            for member in repo_root.glob(pattern):
                if (member / "Cargo.toml").is_file():
                    crates += 1

    rust_prod_loc = 0
    rust_tests = 0
    prod_unwrap = 0
    prod_expect = 0
    prod_panic = 0
    prod_unsafe = 0

    for root_dir in ("core", "lib", "cli", "apps"):
        base = repo_root / root_dir
        if not base.exists():
            continue
        for rs_file in base.rglob("*.rs"):
            rel = rs_file.relative_to(repo_root)
            if "target" in rel.parts or "node_modules" in rel.parts:
                continue
            text = rs_file.read_text(encoding="utf-8", errors="ignore")
            rust_tests += len(RUST_TEST_ATTR_RE.findall(text))
            if _is_rust_test_path(rel):
                continue
            prod = _production_slice(text)
            rust_prod_loc += sum(1 for line in prod.splitlines() if line.strip())
            sanitized = _strip_comments_and_strings(prod)
            prod_unwrap += len(re.findall(r"\.unwrap\s*\(", sanitized))
            prod_expect += len(re.findall(r"\.expect\s*\(", sanitized))
            prod_panic += len(re.findall(r"\b(?:panic|todo|unimplemented)\s*!", sanitized))
            prod_unsafe += len(re.findall(r"\bunsafe\b", sanitized))

    ipc_cmds = _extract_ipc_commands(repo_root / "apps/vesta-gui/src-tauri/src/main.rs")
    mocked_cmds = _extract_mocked_commands(repo_root / "apps/vesta-gui/browser-tests/vesta-mock.mjs")

    spec_dir = repo_root / "apps/vesta-gui/browser-tests"
    spec_files = sorted(spec_dir.glob("*.spec.mjs")) if spec_dir.exists() else []
    specs_text = "\n".join(p.read_text(encoding="utf-8", errors="ignore") for p in spec_files)
    ipc_spec_referenced = sum(
        1 for cmd in ipc_cmds if re.search(rf"\b{re.escape(cmd)}\b", specs_text)
    )
    playwright_test_decls = len(re.findall(r"\btest\s*\(", specs_text))

    mcp_rs = repo_root / "cli/vesta-mcp/src/lib.rs"
    mcp_tools = (
        len(re.findall(r"#\[tool\([^\]]*\)\]", mcp_rs.read_text(encoding="utf-8"), re.S))
        if mcp_rs.exists()
        else 0
    )

    vesta_cli_rs = repo_root / "cli/vesta-cli/src/lib.rs"
    cli_workflows = (
        len(re.findall(r'\.subcommand\s*\(\s*Command::new\("[^"]+"\)', vesta_cli_rs.read_text(encoding="utf-8")))
        if vesta_cli_rs.exists()
        else 0
    )

    renderer = repo_root / "apps/vesta-gui/src/lib/components/PluginRenderer.svelte"
    plugin_widgets = (
        len(set(re.findall(r"""node\.type\s*===\s*['"]([a-zA-Z0-9_-]+)['"]""", renderer.read_text(encoding="utf-8"))))
        if renderer.exists()
        else 0
    )

    locales_dir = repo_root / "apps/vesta-gui/src/lib/i18n/locales"
    locales = len(list(locales_dir.glob("*.json"))) if locales_dir.exists() else 0

    src_dir = repo_root / "apps/vesta-gui/src"
    vitest_files = 0
    vitest_cases = 0
    if src_dir.exists():
        for tf in src_dir.rglob("*.test.*"):
            if tf.suffix in {".ts", ".js", ".mts", ".mjs"}:
                vitest_files += 1
                ttxt = tf.read_text(encoding="utf-8", errors="ignore")
                vitest_cases += len(re.findall(r"\b(?:it|test)\s*\(", ttxt))

    return CodebaseMetrics(
        workspace_crates=crates,
        rust_prod_loc=rust_prod_loc,
        rust_tests=rust_tests,
        prod_unwrap=prod_unwrap,
        prod_expect=prod_expect,
        prod_panic=prod_panic,
        prod_unsafe=prod_unsafe,
        ipc_total=len(ipc_cmds),
        ipc_mocked=len(set(ipc_cmds) & mocked_cmds),
        ipc_spec_referenced=ipc_spec_referenced,
        mcp_tools=mcp_tools,
        cli_workflows=cli_workflows,
        plugin_widgets=plugin_widgets,
        locales=locales,
        vitest_files=vitest_files,
        vitest_cases=vitest_cases,
        playwright_files=len(spec_files),
        playwright_test_decls=playwright_test_decls,
    )


def _require_str(
    item: dict[str, Any], field: str, ctx: str, errors: list[str], *, allow_empty: bool = False
) -> str:
    val = item.get(field)
    if not isinstance(val, str):
        errors.append(f"{ctx}: missing or non-string field '{field}'")
        return ""
    if not allow_empty and not val.strip():
        errors.append(f"{ctx}: field '{field}' must not be empty")
    return val


def _optional_str(item: dict[str, Any], field: str, ctx: str, errors: list[str], default: str = "") -> str:
    if field not in item:
        return default
    val = item[field]
    if not isinstance(val, str):
        errors.append(f"{ctx}: field '{field}' must be a string")
        return default
    return val


def _optional_str_list(item: dict[str, Any], field: str, ctx: str, errors: list[str]) -> list[str]:
    if field not in item:
        return []
    val = item[field]
    if not isinstance(val, list) or not all(isinstance(v, str) for v in val):
        errors.append(f"{ctx}: field '{field}' must be a list of strings")
        return []
    return [v.strip() for v in val if v.strip()]


def _require_enum(
    item: dict[str, Any], field: str, allowed: set[str], ctx: str, errors: list[str]
) -> str:
    val = _require_str(item, field, ctx, errors)
    if val and val not in allowed:
        errors.append(f"{ctx}: invalid {field}='{val}' (expected one of {sorted(allowed)})")
    return val


def _optional_enum(
    item: dict[str, Any], field: str, allowed: set[str], ctx: str, errors: list[str], default: str
) -> str:
    val = _optional_str(item, field, ctx, errors, default=default)
    if val and val not in allowed:
        errors.append(f"{ctx}: invalid {field}='{val}' (expected one of {sorted(allowed)})")
    return val


def _optional_date(item: dict[str, Any], field: str, ctx: str, errors: list[str]) -> str:
    val = _optional_str(item, field, ctx, errors, default="")
    if val and not DATE_RE.match(val):
        errors.append(f"{ctx}: {field} must be YYYY-MM-DD")
    return val


def _check_dag_cycles(deps_by_id: dict[str, list[str]], errors: list[str]) -> None:
    state: dict[str, int] = {}  # 0=unvisited, 1=visiting, 2=done

    def dfs(node: str, stack: list[str]) -> None:
        st = state.get(node, 0)
        if st == 2:
            return
        if st == 1:
            cycle = " -> ".join([*stack[stack.index(node) :], node])
            errors.append(f"roadmap.toml: dependency cycle detected ({cycle})")
            return
        state[node] = 1
        stack.append(node)
        for dep in deps_by_id.get(node, []):
            if dep in deps_by_id:
                dfs(dep, stack)
        stack.pop()
        state[node] = 2

    for nid in deps_by_id:
        if state.get(nid, 0) == 0:
            dfs(nid, [])


def load_and_validate(repo_root: pathlib.Path) -> tuple[dict[str, dict[str, Any]], list[str]]:
    """Load and validate all scorecard catalogs (`scorecard/*.toml` and optional `audit_log.jsonl`)."""
    scorecard_dir = repo_root / "scorecard"
    required_files = {
        "features": scorecard_dir / "features.toml",
        "reliability": scorecard_dir / "reliability.toml",
        "performance": scorecard_dir / "performance.toml",
        "bugs": scorecard_dir / "bugs.toml",
    }
    optional_files = {
        "milestones": scorecard_dir / "milestones.toml",
        "roadmap": scorecard_dir / "roadmap.toml",
        "tech_debt": scorecard_dir / "tech_debt.toml",
    }
    errors: list[str] = []
    parsed: dict[str, dict[str, Any]] = {}

    def _load_toml_doc(key: str, path: pathlib.Path, *, required: bool) -> None:
        if not path.is_file():
            if required:
                errors.append(f"Missing scorecard file: {path.relative_to(repo_root)}")
            return
        try:
            doc = tomllib.loads(path.read_text(encoding="utf-8"))
        except tomllib.TOMLDecodeError as exc:
            errors.append(f"Invalid TOML in {path.name}: {exc}")
            return
        if doc.get("schema_version") not in {1, 2}:
            errors.append(f"{path.name}: expected schema_version = 1")
        if not DATE_RE.match(str(doc.get("last_updated", ""))):
            errors.append(f"{path.name}: invalid or missing last_updated YYYY-MM-DD")
        items = doc.get("item")
        if not isinstance(items, list):
            errors.append(f"{path.name}: must define [[item]] entries or item = []")
            return
        if key in {"features", "reliability"} and not items:
            errors.append(f"{path.name}: must define non-empty [[item]] entries")
            return
        parsed[key] = doc

    for key, path in required_files.items():
        _load_toml_doc(key, path, required=True)
    for key, path in optional_files.items():
        _load_toml_doc(key, path, required=False)

    if errors:
        return parsed, errors

    fallback_date = str(parsed["features"]["last_updated"])
    for key in optional_files:
        if key not in parsed:
            parsed[key] = {"schema_version": 1, "last_updated": fallback_date, "item": [], "_present": False}
        else:
            parsed[key]["_present"] = True

    audit_log_path = scorecard_dir / "audit_log.jsonl"
    audit_runs: list[dict[str, Any]] = []
    if audit_log_path.is_file():
        seen_run_ids: set[str] = set()
        for line_no, raw in enumerate(audit_log_path.read_text(encoding="utf-8").splitlines(), start=1):
            stripped = raw.strip()
            if not stripped:
                continue
            ctx = f"audit_log.jsonl:{line_no}"
            try:
                entry = json.loads(stripped)
            except json.JSONDecodeError as exc:
                errors.append(f"{ctx}: invalid JSON ({exc})")
                continue
            if not isinstance(entry, dict):
                errors.append(f"{ctx}: entry must be a JSON object")
                continue
            rid = _require_str(entry, "id", ctx, errors)
            if rid:
                if rid in seen_run_ids:
                    errors.append(f"{ctx}: duplicate audit run id '{rid}'")
                seen_run_ids.add(rid)
            _require_str(entry, "timestamp", ctx, errors)
            _require_str(entry, "scope", ctx, errors)
            _require_enum(entry, "outcome", AUDIT_OUTCOME_VALUES, ctx, errors)
            _require_str(entry, "summary", ctx, errors)
            _optional_str(entry, "milestone_id", ctx, errors, default="")
            _optional_str(entry, "actor", ctx, errors, default="agent")
            _optional_str(entry, "git_sha", ctx, errors, default="")
            if "gates" in entry and not isinstance(entry["gates"], list):
                errors.append(f"{ctx}: 'gates' must be a list")
            if "metrics" in entry and not isinstance(entry["metrics"], dict):
                errors.append(f"{ctx}: 'metrics' must be an object")
            audit_runs.append(entry)
    parsed["audit_runs"] = {
        "schema_version": 1,
        "last_updated": fallback_date,
        "item": audit_runs,
        "_present": audit_log_path.is_file(),
    }

    audit_refs: dict[str, str] = {}

    # 1. features.toml
    feat_ids: set[str] = set()
    for idx, item in enumerate(parsed["features"]["item"], start=1):
        ctx = f"features.toml[[{idx}]]"
        fid = _require_str(item, "id", ctx, errors)
        if fid:
            if fid in feat_ids:
                errors.append(f"{ctx}: duplicate feature id '{fid}'")
            feat_ids.add(fid)
        _require_enum(item, "area", set(AREA_LABELS), ctx, errors)
        _require_str(item, "feature", ctx, errors)
        for col in ("gui", "cli", "mcp", "docs", "unit_tests", "playwright", "smoke"):
            _require_enum(item, col, COVERAGE_VALUES, ctx, errors)
        _require_enum(item, "audit_status", AUDIT_STATUS_VALUES, ctx, errors)
        la = _require_str(item, "last_audited", ctx, errors)
        if la and not DATE_RE.match(la):
            errors.append(f"{ctx}: last_audited must be YYYY-MM-DD")
        _require_str(item, "notes", ctx, errors)

    # 2. reliability.toml
    rel_ids: set[str] = set()
    for idx, item in enumerate(parsed["reliability"]["item"], start=1):
        ctx = f"reliability.toml[[{idx}]]"
        rid = _require_str(item, "id", ctx, errors)
        if rid:
            if rid in rel_ids:
                errors.append(f"{ctx}: duplicate id '{rid}'")
            rel_ids.add(rid)
        _require_enum(item, "area", set(AREA_LABELS), ctx, errors)
        _require_str(item, "control", ctx, errors)
        _require_enum(item, "status", RELIABILITY_STATUS_VALUES, ctx, errors)
        _require_str(item, "target", ctx, errors)
        _require_str(item, "evidence", ctx, errors)
        _require_str(item, "notes", ctx, errors)

    # 3. performance.toml
    perf_ids: set[str] = set()
    for idx, item in enumerate(parsed["performance"]["item"], start=1):
        ctx = f"performance.toml[[{idx}]]"
        pid = _require_str(item, "id", ctx, errors)
        if pid:
            if pid in perf_ids:
                errors.append(f"{ctx}: duplicate id '{pid}'")
            perf_ids.add(pid)
        aref = _optional_str(item, "audit_ref", ctx, errors, default="").strip()
        if aref:
            if aref in audit_refs:
                errors.append(f"{ctx}: duplicate audit_ref '{aref}' (seen in {audit_refs[aref]})")
            audit_refs[aref] = f"performance:{pid}"
        _require_enum(item, "area", set(AREA_LABELS), ctx, errors)
        _require_enum(item, "severity", SEVERITY_VALUES, ctx, errors)
        _require_enum(item, "status", WORK_STATUS_VALUES, ctx, errors)
        _require_str(item, "target", ctx, errors)
        _require_str(item, "summary", ctx, errors)
        _require_str(item, "impact", ctx, errors)
        _require_str(item, "fix_plan", ctx, errors)
        _require_str(item, "verification", ctx, errors)
        _optional_enum(item, "priority", PRIORITY_VALUES, ctx, errors, "P2")
        fid = _optional_str(item, "feature_id", ctx, errors, default="")
        if fid and fid not in feat_ids:
            errors.append(f"{ctx}: unknown feature_id '{fid}'")
        _optional_str(item, "baseline_metric", ctx, errors, default="")
        _optional_str(item, "target_metric", ctx, errors, default="")
        _optional_str(item, "achieved_metric", ctx, errors, default="")
        _optional_str(item, "fixed_commit", ctx, errors, default="")
        _optional_date(item, "opened_at", ctx, errors)
        _optional_date(item, "closed_at", ctx, errors)

    # 4. bugs.toml
    bug_ids: set[str] = set()
    for idx, item in enumerate(parsed["bugs"]["item"], start=1):
        ctx = f"bugs.toml[[{idx}]]"
        bid = _require_str(item, "id", ctx, errors)
        if bid:
            if bid in bug_ids:
                errors.append(f"{ctx}: duplicate id '{bid}'")
            bug_ids.add(bid)
        aref = _optional_str(item, "audit_ref", ctx, errors, default="").strip()
        if aref:
            if aref in audit_refs:
                errors.append(f"{ctx}: duplicate audit_ref '{aref}' (seen in {audit_refs[aref]})")
            audit_refs[aref] = f"bugs:{bid}"
        _require_enum(item, "area", set(AREA_LABELS), ctx, errors)
        _require_enum(item, "severity", SEVERITY_VALUES, ctx, errors)
        _require_enum(item, "category", BUG_CATEGORY_VALUES, ctx, errors)
        status = _require_enum(item, "status", WORK_STATUS_VALUES, ctx, errors)
        _require_str(item, "target", ctx, errors)
        _require_str(item, "summary", ctx, errors)
        res = _require_str(item, "resolution", ctx, errors, allow_empty=(status != "fixed"))
        if status == "fixed" and not res.strip():
            errors.append(f"{ctx}: fixed item '{bid}' requires non-empty 'resolution'")
        _optional_enum(item, "priority", PRIORITY_VALUES, ctx, errors, "P2")
        _optional_enum(item, "triage_state", TRIAGE_STATE_VALUES, ctx, errors, "new")
        fid = _optional_str(item, "feature_id", ctx, errors, default="")
        if fid and fid not in feat_ids:
            errors.append(f"{ctx}: unknown feature_id '{fid}'")
        _optional_str_list(item, "affected_files", ctx, errors)
        _optional_str(item, "repro_steps", ctx, errors, default="")
        _optional_str(item, "root_cause", ctx, errors, default="")
        _optional_str(item, "regression_test", ctx, errors, default="")
        _optional_str(item, "fixed_commit", ctx, errors, default="")
        _optional_str(item, "source", ctx, errors, default="audit")
        _optional_date(item, "opened_at", ctx, errors)
        _optional_date(item, "updated_at", ctx, errors)
        _optional_date(item, "closed_at", ctx, errors)

    # 5. milestones.toml (optional)
    milestone_ids: set[str] = set()
    for idx, item in enumerate(parsed["milestones"]["item"], start=1):
        ctx = f"milestones.toml[[{idx}]]"
        mid = _require_str(item, "id", ctx, errors)
        if mid:
            if mid in milestone_ids:
                errors.append(f"{ctx}: duplicate id '{mid}'")
            milestone_ids.add(mid)
        _require_str(item, "title", ctx, errors)
        _require_enum(item, "kind", MILESTONE_KIND_VALUES, ctx, errors)
        _require_enum(item, "status", MILESTONE_STATUS_VALUES, ctx, errors)
        _optional_str(item, "target_release", ctx, errors, default="")
        _optional_date(item, "started_at", ctx, errors)
        _optional_date(item, "completed_at", ctx, errors)
        _optional_str(item, "exit_criteria", ctx, errors, default="")
        _optional_str(item, "summary", ctx, errors, default="")

    # 6. roadmap.toml (optional)
    roadmap_ids: set[str] = set()
    deps_by_id: dict[str, list[str]] = {}
    for idx, item in enumerate(parsed["roadmap"]["item"], start=1):
        ctx = f"roadmap.toml[[{idx}]]"
        rmid = _require_str(item, "id", ctx, errors)
        if rmid:
            if rmid in roadmap_ids:
                errors.append(f"{ctx}: duplicate id '{rmid}'")
            roadmap_ids.add(rmid)
        _require_enum(item, "area", set(AREA_LABELS), ctx, errors)
        _require_str(item, "title", ctx, errors)
        _require_enum(item, "status", ROADMAP_STATUS_VALUES, ctx, errors)
        _require_enum(item, "priority", PRIORITY_VALUES, ctx, errors)
        _optional_enum(item, "effort", EFFORT_VALUES, ctx, errors, "M")
        mid = _optional_str(item, "milestone_id", ctx, errors, default="")
        if mid and mid not in milestone_ids:
            errors.append(f"{ctx}: unknown milestone_id '{mid}'")
        deps = _optional_str_list(item, "depends_on", ctx, errors)
        if rmid:
            deps_by_id[rmid] = deps
        pfid = _optional_str(item, "promoted_feature_id", ctx, errors, default="")
        if pfid and pfid not in feat_ids:
            errors.append(f"{ctx}: unknown promoted_feature_id '{pfid}'")
        _optional_str(item, "design_notes", ctx, errors, default="")
        _optional_str(item, "acceptance", ctx, errors, default="")
        _optional_date(item, "created_at", ctx, errors)
        _optional_date(item, "updated_at", ctx, errors)

    for rmid, deps in deps_by_id.items():
        for dep in deps:
            if dep == rmid:
                errors.append(f"roadmap.toml: '{rmid}' cannot depend on itself")
            elif dep not in roadmap_ids:
                errors.append(f"roadmap.toml: '{rmid}' references unknown dependency '{dep}'")
    _check_dag_cycles(deps_by_id, errors)

    # 7. tech_debt.toml (optional)
    debt_ids: set[str] = set()
    for idx, item in enumerate(parsed["tech_debt"]["item"], start=1):
        ctx = f"tech_debt.toml[[{idx}]]"
        did = _require_str(item, "id", ctx, errors)
        if did:
            if did in debt_ids:
                errors.append(f"{ctx}: duplicate id '{did}'")
            debt_ids.add(did)
        _require_enum(item, "area", set(AREA_LABELS), ctx, errors)
        _require_enum(item, "kind", TECH_DEBT_KIND_VALUES, ctx, errors)
        _require_enum(item, "severity", SEVERITY_VALUES, ctx, errors)
        _optional_enum(item, "priority", PRIORITY_VALUES, ctx, errors, "P2")
        _optional_enum(item, "effort", EFFORT_VALUES, ctx, errors, "M")
        _require_enum(item, "status", TECH_DEBT_STATUS_VALUES, ctx, errors)
        fid = _optional_str(item, "feature_id", ctx, errors, default="")
        if fid and fid not in feat_ids:
            errors.append(f"{ctx}: unknown feature_id '{fid}'")
        _require_str(item, "target", ctx, errors)
        _require_str(item, "summary", ctx, errors)
        _optional_str(item, "rationale", ctx, errors, default="")
        _optional_str(item, "fix_plan", ctx, errors, default="")
        _optional_str(item, "verification", ctx, errors, default="")
        _optional_str(item, "fixed_commit", ctx, errors, default="")
        _optional_date(item, "opened_at", ctx, errors)
        _optional_date(item, "closed_at", ctx, errors)

    return parsed, errors


def _md_escape(text: str) -> str:
    return text.replace("|", "\\|").replace("\n", " ").strip()


def _badge(val: str) -> str:
    return {
        "yes": "Yes",
        "partial": "Partial",
        "no": "No",
        "na": "N/A",
        "verified": "Verified",
        "issues_found": "Issues",
        "unaudited": "Unaudited",
        "pass": "Pass",
        "fail": "Fail",
    }.get(val, val)


def render_scorecard_md(parsed: dict[str, dict[str, Any]], m: CodebaseMetrics) -> str:
    """Deterministically render docs/SCORECARD.md from validated catalogs + live metrics."""
    features = parsed["features"]["item"]
    reliability = parsed["reliability"]["item"]
    perf = parsed["performance"]["item"]
    bugs = parsed["bugs"]["item"]
    milestones = parsed.get("milestones", {}).get("item", [])
    roadmap = parsed.get("roadmap", {}).get("item", [])
    tech_debt = parsed.get("tech_debt", {}).get("item", [])
    audit_runs = parsed.get("audit_runs", {}).get("item", [])

    date_candidates = [
        parsed["features"]["last_updated"],
        parsed["reliability"]["last_updated"],
        parsed["performance"]["last_updated"],
        parsed["bugs"]["last_updated"],
    ]
    for opt_key in ("milestones", "roadmap", "tech_debt"):
        if parsed.get(opt_key, {}).get("_present"):
            date_candidates.append(parsed[opt_key]["last_updated"])
    last_updated = max(date_candidates)
    wave = parsed["features"].get("audit_wave", "wave-1")

    lines: list[str] = [
        "# Vesta Feature Scorecard & Audit Dashboard",
        "",
        f"> **Auto-generated** by [`build-scripts/generate_scorecard.py`](../build-scripts/generate_scorecard.py) "
        f"from [`scorecard/*.toml`](../scorecard/features.toml) · **Wave:** `{wave}` · **Last Updated:** `{last_updated}`  ",
        "> Do not edit manually; use `python3 build-scripts/scorecard_db.py ...` or update `scorecard/*.toml` and re-run `python3 build-scripts/generate_scorecard.py`.",
        "",
        "## Live Codebase & Test Metrics",
        "",
        "| Metric | Value | Source |",
        "|---|---|---|",
        f"| Cargo workspace crates | {m.workspace_crates} | `Cargo.toml` (`core/`, `lib/`, `cli/`, `apps/`) |",
        f"| Rust production LOC (non-test) | {m.rust_prod_loc:,} | `core/`, `lib/`, `cli/`, `apps/*/src-tauri/src/` |",
        f"| Rust unit & integration `#[test]` cases | {m.rust_tests} | Workspace `*.rs` |",
        f"| Rust prod `.unwrap()` / `.expect()` / `panic!()` / `unsafe` | {m.prod_unwrap} / {m.prod_expect} / {m.prod_panic} / {m.prod_unsafe} | Comment/test-stripped scan |",
        f"| Registered Tauri IPC commands | {m.ipc_total} | `apps/vesta-gui/src-tauri/src/main.rs` |",
        f"| Playwright mock handlers (`vesta-mock.mjs`) | {m.ipc_mocked}/{m.ipc_total} | `apps/vesta-gui/browser-tests/vesta-mock.mjs` |",
        f"| IPC names referenced in Playwright specs | {m.ipc_spec_referenced}/{m.ipc_total} | `apps/vesta-gui/browser-tests/*.spec.mjs` |",
        f"| Vitest files / cases | {m.vitest_files} / {m.vitest_cases} | `apps/vesta-gui/src/**/*.test.*` |",
        f"| Playwright spec files / `test()` decls | {m.playwright_files} / {m.playwright_test_decls} | `apps/vesta-gui/browser-tests/*.spec.mjs` |",
        f"| MCP tools (`vesta-mcp`) | {m.mcp_tools} | `cli/vesta-mcp/src/lib.rs` |",
        f"| Unified `vesta-cli` workflows | {m.cli_workflows} | `cli/vesta-cli/src/lib.rs` |",
        f"| Plugin SDK widget primitives | {m.plugin_widgets} | `PluginRenderer.svelte` |",
        f"| Frontend localization catalogs | {m.locales} | `apps/vesta-gui/src/lib/i18n/locales/*.json` |",
        "",
        "## Executive Summary by Area",
        "",
        f"> *Coverage denominators:* `GUI`, `CLI`, `MCP`, `Playwright`, and `Smoke` count only applicable features (excluding `N/A`), "
        f"whereas `Docs`, `Unit Tests`, and `Verified` cover all {len(features)} features.",
        "",
        "| Area | Features | GUI | CLI | MCP | Docs | Unit Tests | Playwright | Smoke | Verified | Open Findings |",
        "|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|",
    ]

    def _cnt(items: list[dict[str, Any]], col: str, val: str = "yes") -> int:
        return sum(1 for x in items if x[col] == val)

    def _applicable_cnt(items: list[dict[str, Any]], col: str) -> int:
        return sum(1 for x in items if x[col] != "na")

    total_open_by_area: dict[str, int] = {a: 0 for a in AREA_LABELS}
    for entry in [*bugs, *perf]:
        if entry["status"] != "fixed":
            total_open_by_area[entry["area"]] += 1

    for area_key, area_title in AREA_LABELS.items():
        area_feats = [f for f in features if f["area"] == area_key]
        lines.append(
            f"| {area_title} | {len(area_feats)} "
            f"| {_cnt(area_feats, 'gui')}/{_applicable_cnt(area_feats, 'gui')} "
            f"| {_cnt(area_feats, 'cli')}/{_applicable_cnt(area_feats, 'cli')} "
            f"| {_cnt(area_feats, 'mcp')}/{_applicable_cnt(area_feats, 'mcp')} "
            f"| {_cnt(area_feats, 'docs')}/{len(area_feats)} "
            f"| {_cnt(area_feats, 'unit_tests')}/{len(area_feats)} "
            f"| {_cnt(area_feats, 'playwright')}/{_applicable_cnt(area_feats, 'playwright')} "
            f"| {_cnt(area_feats, 'smoke')}/{_applicable_cnt(area_feats, 'smoke')} "
            f"| {_cnt(area_feats, 'audit_status', 'verified')}/{len(area_feats)} "
            f"| {total_open_by_area[area_key]} |"
        )

    lines.append(
        f"| **Total** | **{len(features)}** "
        f"| **{_cnt(features, 'gui')}/{_applicable_cnt(features, 'gui')}** "
        f"| **{_cnt(features, 'cli')}/{_applicable_cnt(features, 'cli')}** "
        f"| **{_cnt(features, 'mcp')}/{_applicable_cnt(features, 'mcp')}** "
        f"| **{_cnt(features, 'docs')}/{len(features)}** "
        f"| **{_cnt(features, 'unit_tests')}/{len(features)}** "
        f"| **{_cnt(features, 'playwright')}/{_applicable_cnt(features, 'playwright')}** "
        f"| **{_cnt(features, 'smoke')}/{_applicable_cnt(features, 'smoke')}** "
        f"| **{_cnt(features, 'audit_status', 'verified')}/{len(features)}** "
        f"| **{sum(total_open_by_area.values())}** |"
    )

    # Findings status summary
    all_findings = [*bugs, *perf]
    open_bugs = [b for b in bugs if b["status"] != "fixed"]
    open_perf = [p for p in perf if p["status"] != "fixed"]
    fixed_bugs_cnt = len(bugs) - len(open_bugs)
    fixed_perf_cnt = len(perf) - len(open_perf)
    lines.extend(
        [
            "",
            "## Findings Summary",
            "",
            f"- **Bugs & Hardening (`bugs.toml`):** {len(open_bugs)} open/deferred"
            + (
                f", {fixed_bugs_cnt} fixed ({len(bugs)} total)"
                if fixed_bugs_cnt
                else f" ({len(bugs)} total)"
            ),
            f"- **Performance (`performance.toml`):** {len(open_perf)} open/deferred"
            + (
                f", {fixed_perf_cnt} fixed ({len(perf)} total)"
                if fixed_perf_cnt
                else f" ({len(perf)} total)"
            ),
        ]
    )
    if all_findings:
        lines.extend(
            [
                "",
                "| Severity | Open / Deferred | Fixed | Total |",
                "|---|---:|---:|---:|",
            ]
        )
        for sev in ("critical", "high", "medium", "low"):
            s_items = [x for x in all_findings if x["severity"] == sev]
            s_fixed = sum(1 for x in s_items if x["status"] == "fixed")
            lines.append(f"| {sev.upper()} | {len(s_items) - s_fixed} | {s_fixed} | {len(s_items)} |")

    # Reliability controls
    lines.extend(
        [
            "",
            "## Reliability & Security Controls",
            "",
            "| ID | Area | Control | Status | Target | Notes |",
            "|---|---|---|---|---|---|",
        ]
    )
    for r in reliability:
        lines.append(
            f"| `{r['id']}` | {AREA_LABELS[r['area']]} | {_md_escape(r['control'])} "
            f"| {_badge(r['status'])} | `{_md_escape(r['target'])}` | {_md_escape(r['notes'])} |"
        )

    # Performance tracker (active/open items; fixed history stays in performance.toml & scorecard.db)
    lines.extend(
        [
            "",
            "## Performance Tracker",
            "",
        ]
    )
    if open_perf:
        lines.extend(
            [
                "| ID | Ref | Severity | Status | Target | Summary | Verification |",
                "|---|---|---|---|---|---|---|",
            ]
        )
        for p in open_perf:
            ref = f"`{p['audit_ref']}`" if p.get("audit_ref") else "-"
            lines.append(
                f"| `{p['id']}` | {ref} | {p['severity'].upper()} | `{p['status']}` "
                f"| `{_md_escape(p['target'])}` | {_md_escape(p['summary'])} | {_md_escape(p['verification'])} |"
            )
    else:
        lines.append("_No open performance optimizations queued._")

    # Full Feature Coverage Matrix
    lines.extend(
        [
            "",
            "## Full Feature Coverage Matrix",
            "",
            "| ID | Area | Feature | GUI | CLI | MCP | Docs | Unit | Playwright | Smoke | Audit |",
            "|---|---|---|---|---|---|---|---|---|---|---|",
        ]
    )
    for f in features:
        lines.append(
            f"| `{f['id']}` | {AREA_LABELS[f['area']]} | {_md_escape(f['feature'])} "
            f"| {_badge(f['gui'])} | {_badge(f['cli'])} | {_badge(f['mcp'])} | {_badge(f['docs'])} "
            f"| {_badge(f['unit_tests'])} | {_badge(f['playwright'])} | {_badge(f['smoke'])} "
            f"| {_badge(f['audit_status'])} |"
        )

    # Open findings
    lines.extend(
        [
            "",
            "## Open Findings",
            "",
        ]
    )
    if open_bugs:
        lines.extend(
            [
                "| ID | Ref | Severity | Status | Area | Target | Summary |",
                "|---|---|---|---|---|---|---|",
            ]
        )
        for b in open_bugs:
            ref = f"`{b['audit_ref']}`" if b.get("audit_ref") else "-"
            lines.append(
                f"| `{b['id']}` | {ref} | {b['severity'].upper()} | `{b['status']}` "
                f"| {AREA_LABELS[b['area']]} | `{_md_escape(b['target'])}` | {_md_escape(b['summary'])} |"
            )
    else:
        lines.append("_No open bugs._")

    # Optional v3 sections (rendered only when populated so legacy fixtures stay identical)
    if milestones or roadmap:
        lines.extend(["", "## Milestones & Roadmap", ""])
        if milestones:
            lines.extend(["| Milestone | Kind | Status | Target | Summary |", "|---|---|---|---|---|"])
            for ms in milestones:
                target_rel = ms.get("target_release") or "-"
                lines.append(
                    f"| `{ms['id']}` | `{ms['kind']}` | `{ms['status']}` | `{_md_escape(target_rel)}` "
                    f"| {_md_escape(ms.get('summary') or ms['title'])} |"
                )
            lines.append("")
        active_rm = [r for r in roadmap if r["status"] not in {"shipped", "dropped"}]
        shipped_rm = sum(1 for r in roadmap if r["status"] == "shipped")
        dropped_rm = sum(1 for r in roadmap if r["status"] == "dropped")
        if active_rm:
            lines.extend(
                [
                    "| ID | Priority | Effort | Status | Area | Title | Milestone |",
                    "|---|---|---|---|---|---|---|",
                ]
            )
            for r in active_rm:
                ms_ref = f"`{r['milestone_id']}`" if r.get("milestone_id") else "-"
                lines.append(
                    f"| `{r['id']}` | `{r['priority']}` | `{r.get('effort', 'M')}` | `{r['status']}` "
                    f"| {AREA_LABELS[r['area']]} | {_md_escape(r['title'])} | {ms_ref} |"
                )
        elif roadmap:
            if dropped_rm == 0:
                lines.append(f"_All {shipped_rm} roadmap items shipped._")
            elif shipped_rm == 0:
                lines.append(f"_All {dropped_rm} roadmap items dropped._")
            else:
                lines.append(
                    f"_No active roadmap items ({shipped_rm} shipped, {dropped_rm} dropped)._"
                )

    if tech_debt:
        open_debt = [d for d in tech_debt if d["status"] not in {"fixed", "wontfix"}]
        closed_debt = len(tech_debt) - len(open_debt)
        lines.extend(
            [
                "",
                "## Technical Debt Backlog",
                "",
                f"- **Items (`tech_debt.toml`):** {len(open_debt)} open/deferred, {closed_debt} resolved ({len(tech_debt)} total)",
            ]
        )
        if open_debt:
            lines.extend(
                [
                    "",
                    "| ID | Kind | Priority | Effort | Status | Area | Target | Summary |",
                    "|---|---|---|---|---|---|---|---|",
                ]
            )
            for d in open_debt:
                lines.append(
                    f"| `{d['id']}` | `{d['kind']}` | `{d.get('priority', 'P2')}` | `{d.get('effort', 'M')}` "
                    f"| `{d['status']}` | {AREA_LABELS[d['area']]} | `{_md_escape(d['target'])}` | {_md_escape(d['summary'])} |"
                )

    if audit_runs:
        lines.extend(
            [
                "",
                "## Recent Audit Runs",
                "",
                "| Run ID | Timestamp | Scope | Outcome | Summary |",
                "|---|---|---|---|---|",
            ]
        )
        for run in audit_runs[-5:]:
            lines.append(
                f"| `{run['id']}` | `{_md_escape(run['timestamp'])}` | `{_md_escape(run['scope'])}` "
                f"| `{run['outcome']}` | {_md_escape(run['summary'])} |"
            )

    lines.append("")
    return "\n".join(lines)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Validate scorecard catalogs and render docs/SCORECARD.md.")
    parser.add_argument(
        "--check",
        action="store_true",
        help="Verify scorecard catalogs and fail if docs/SCORECARD.md is out of date.",
    )
    parser.add_argument(
        "--repo-root",
        type=pathlib.Path,
        default=pathlib.Path(__file__).resolve().parents[1],
        help="Repository root directory.",
    )
    args = parser.parse_args(argv)
    repo_root = args.repo_root.resolve()

    parsed, errors = load_and_validate(repo_root)
    if errors:
        print("Scorecard validation failed:", file=sys.stderr)
        for err in errors:
            print(f"  - {err}", file=sys.stderr)
        return 1

    metrics = compute_metrics(repo_root)
    rendered = render_scorecard_md(parsed, metrics)
    out_path = repo_root / "docs/SCORECARD.md"

    if args.check:
        if not out_path.is_file():
            print(f"Missing {out_path}; run python3 build-scripts/generate_scorecard.py", file=sys.stderr)
            return 1
        current = out_path.read_text(encoding="utf-8")
        if current != rendered:
            print(
                f"{out_path.relative_to(repo_root)} is stale; run python3 build-scripts/generate_scorecard.py",
                file=sys.stderr,
            )
            return 1
        print(
            f"Scorecard OK ({len(parsed['features']['item'])} features, "
            f"{len(parsed['bugs']['item']) + len(parsed['performance']['item'])} tracked findings)."
        )
        return 0

    out_path.write_text(rendered, encoding="utf-8")
    print(f"Generated {out_path.relative_to(repo_root)}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

#!/usr/bin/env python3
"""Maintain, verify, and query the tracked SQLite database (`scorecard/scorecard.db`) for `scorecard/*`."""

from __future__ import annotations

import argparse
from collections.abc import Iterator
import contextlib
import datetime
import fnmatch
import json
import os
import pathlib
import shutil
import sqlite3
import subprocess
import sys
import tempfile
import tomllib
from typing import Any

SCRIPT_DIR = pathlib.Path(__file__).resolve().parent
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

import generate_scorecard as gs  # noqa: E402

SCHEMA_USER_VERSION = 3

TOML_FILES = {
    "features": "features.toml",
    "reliability": "reliability.toml",
    "performance": "performance.toml",
    "bugs": "bugs.toml",
}
OPTIONAL_TOML_FILES = {
    "milestones": "milestones.toml",
    "roadmap": "roadmap.toml",
    "tech_debt": "tech_debt.toml",
}
AUDIT_LOG_FILE = "audit_log.jsonl"
IMPACT_MAP_FILE = "impact_map.toml"

FEATURE_FIELDS = (
    "id",
    "area",
    "feature",
    "gui",
    "cli",
    "mcp",
    "docs",
    "unit_tests",
    "playwright",
    "smoke",
    "audit_status",
    "last_audited",
    "notes",
)
RELIABILITY_FIELDS = ("id", "area", "control", "status", "target", "evidence", "notes")
PERFORMANCE_CORE_FIELDS = (
    "id",
    "audit_ref",
    "area",
    "severity",
    "status",
    "target",
    "summary",
    "impact",
    "fix_plan",
    "verification",
)
PERFORMANCE_EXTRA_FIELDS = (
    "priority",
    "feature_id",
    "baseline_metric",
    "target_metric",
    "achieved_metric",
    "fixed_commit",
    "opened_at",
    "closed_at",
)
PERFORMANCE_FIELDS = PERFORMANCE_CORE_FIELDS + PERFORMANCE_EXTRA_FIELDS

BUG_CORE_FIELDS = (
    "id",
    "audit_ref",
    "area",
    "severity",
    "category",
    "status",
    "target",
    "summary",
    "resolution",
)
BUG_EXTRA_FIELDS = (
    "priority",
    "triage_state",
    "feature_id",
    "affected_files",
    "repro_steps",
    "root_cause",
    "regression_test",
    "fixed_commit",
    "source",
    "opened_at",
    "updated_at",
    "closed_at",
)
BUG_FIELDS = BUG_CORE_FIELDS + BUG_EXTRA_FIELDS

MILESTONE_FIELDS = (
    "id",
    "title",
    "kind",
    "status",
    "target_release",
    "started_at",
    "completed_at",
    "exit_criteria",
    "summary",
)
ROADMAP_FIELDS = (
    "id",
    "area",
    "title",
    "status",
    "priority",
    "effort",
    "milestone_id",
    "depends_on",
    "promoted_feature_id",
    "design_notes",
    "acceptance",
    "created_at",
    "updated_at",
)
TECH_DEBT_FIELDS = (
    "id",
    "area",
    "kind",
    "severity",
    "priority",
    "effort",
    "status",
    "feature_id",
    "target",
    "summary",
    "rationale",
    "fix_plan",
    "verification",
    "fixed_commit",
    "opened_at",
    "closed_at",
)

TABLE_FIELDS = {
    "features": FEATURE_FIELDS,
    "reliability": RELIABILITY_FIELDS,
    "performance": PERFORMANCE_FIELDS,
    "bugs": BUG_FIELDS,
    "milestones": MILESTONE_FIELDS,
    "roadmap": ROADMAP_FIELDS,
    "tech_debt": TECH_DEBT_FIELDS,
}

SCHEMA_SQL = """
PRAGMA page_size = 1024;
PRAGMA foreign_keys = ON;

CREATE TABLE meta (
    source TEXT PRIMARY KEY,
    schema_version INTEGER NOT NULL,
    last_updated TEXT NOT NULL,
    audit_wave TEXT NOT NULL
);

CREATE TABLE features (
    seq INTEGER PRIMARY KEY,
    id TEXT UNIQUE NOT NULL,
    area TEXT NOT NULL,
    feature TEXT NOT NULL,
    gui TEXT NOT NULL CHECK (gui IN ('yes','partial','no','na')),
    cli TEXT NOT NULL CHECK (cli IN ('yes','partial','no','na')),
    mcp TEXT NOT NULL CHECK (mcp IN ('yes','partial','no','na')),
    docs TEXT NOT NULL CHECK (docs IN ('yes','partial','no','na')),
    unit_tests TEXT NOT NULL CHECK (unit_tests IN ('yes','partial','no','na')),
    playwright TEXT NOT NULL CHECK (playwright IN ('yes','partial','no','na')),
    smoke TEXT NOT NULL CHECK (smoke IN ('yes','partial','no','na')),
    audit_status TEXT NOT NULL CHECK (audit_status IN ('verified','partial','issues_found','unaudited')),
    last_audited TEXT NOT NULL,
    notes TEXT NOT NULL
);

CREATE TABLE reliability (
    seq INTEGER PRIMARY KEY,
    id TEXT UNIQUE NOT NULL,
    area TEXT NOT NULL,
    control TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('pass','partial','fail')),
    target TEXT NOT NULL,
    evidence TEXT NOT NULL,
    notes TEXT NOT NULL
);

CREATE TABLE performance (
    seq INTEGER PRIMARY KEY,
    id TEXT UNIQUE NOT NULL,
    audit_ref TEXT NOT NULL DEFAULT '',
    area TEXT NOT NULL,
    severity TEXT NOT NULL CHECK (severity IN ('critical','high','medium','low')),
    status TEXT NOT NULL CHECK (status IN ('open','in_progress','fixed','deferred')),
    target TEXT NOT NULL,
    summary TEXT NOT NULL,
    impact TEXT NOT NULL,
    fix_plan TEXT NOT NULL,
    verification TEXT NOT NULL,
    priority TEXT NOT NULL DEFAULT 'P2' CHECK (priority IN ('P0','P1','P2','P3')),
    feature_id TEXT NOT NULL DEFAULT '',
    baseline_metric TEXT NOT NULL DEFAULT '',
    target_metric TEXT NOT NULL DEFAULT '',
    achieved_metric TEXT NOT NULL DEFAULT '',
    fixed_commit TEXT NOT NULL DEFAULT '',
    opened_at TEXT NOT NULL DEFAULT '',
    closed_at TEXT NOT NULL DEFAULT ''
);
CREATE UNIQUE INDEX idx_perf_audit_ref ON performance(audit_ref) WHERE audit_ref != '';

CREATE TABLE bugs (
    seq INTEGER PRIMARY KEY,
    id TEXT UNIQUE NOT NULL,
    audit_ref TEXT NOT NULL DEFAULT '',
    area TEXT NOT NULL,
    severity TEXT NOT NULL CHECK (severity IN ('critical','high','medium','low')),
    category TEXT NOT NULL CHECK (category IN ('security','panic','bug','doc_drift','test_gap')),
    status TEXT NOT NULL CHECK (status IN ('open','in_progress','fixed','deferred')),
    target TEXT NOT NULL,
    summary TEXT NOT NULL,
    resolution TEXT NOT NULL,
    priority TEXT NOT NULL DEFAULT 'P2' CHECK (priority IN ('P0','P1','P2','P3')),
    triage_state TEXT NOT NULL DEFAULT 'new' CHECK (triage_state IN ('new','triaged','confirmed','needs_info','duplicate','wontfix')),
    feature_id TEXT NOT NULL DEFAULT '',
    affected_files_json TEXT NOT NULL DEFAULT '[]',
    repro_steps TEXT NOT NULL DEFAULT '',
    root_cause TEXT NOT NULL DEFAULT '',
    regression_test TEXT NOT NULL DEFAULT '',
    fixed_commit TEXT NOT NULL DEFAULT '',
    source TEXT NOT NULL DEFAULT 'audit',
    opened_at TEXT NOT NULL DEFAULT '',
    updated_at TEXT NOT NULL DEFAULT '',
    closed_at TEXT NOT NULL DEFAULT ''
);
CREATE UNIQUE INDEX idx_bugs_audit_ref ON bugs(audit_ref) WHERE audit_ref != '';

CREATE TABLE impact_rules (
    seq INTEGER PRIMARY KEY,
    id TEXT UNIQUE NOT NULL,
    area TEXT NOT NULL,
    feature_ids_json TEXT NOT NULL,
    paths_json TEXT NOT NULL,
    rust_crates_json TEXT NOT NULL,
    vitest_filters_json TEXT NOT NULL,
    playwright_specs_json TEXT NOT NULL
);

CREATE TABLE impact_rule_features (
    rule_id TEXT NOT NULL REFERENCES impact_rules(id) ON DELETE CASCADE,
    feature_id TEXT NOT NULL REFERENCES features(id) ON DELETE CASCADE,
    PRIMARY KEY (rule_id, feature_id)
);

CREATE TABLE impact_rule_paths (
    rule_id TEXT NOT NULL REFERENCES impact_rules(id) ON DELETE CASCADE,
    pattern TEXT NOT NULL,
    PRIMARY KEY (rule_id, pattern)
);

CREATE TABLE milestones (
    seq INTEGER PRIMARY KEY,
    id TEXT UNIQUE NOT NULL,
    title TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('release','audit_wave','initiative')),
    status TEXT NOT NULL CHECK (status IN ('planned','active','completed','cancelled')),
    target_release TEXT NOT NULL DEFAULT '',
    started_at TEXT NOT NULL DEFAULT '',
    completed_at TEXT NOT NULL DEFAULT '',
    exit_criteria TEXT NOT NULL DEFAULT '',
    summary TEXT NOT NULL DEFAULT ''
);

CREATE TABLE roadmap (
    seq INTEGER PRIMARY KEY,
    id TEXT UNIQUE NOT NULL,
    area TEXT NOT NULL,
    title TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('proposed','planned','in_progress','blocked','shipped','dropped')),
    priority TEXT NOT NULL CHECK (priority IN ('P0','P1','P2','P3')),
    effort TEXT NOT NULL DEFAULT 'M' CHECK (effort IN ('XS','S','M','L','XL')),
    milestone_id TEXT NOT NULL DEFAULT '',
    depends_on_json TEXT NOT NULL DEFAULT '[]',
    promoted_feature_id TEXT NOT NULL DEFAULT '',
    design_notes TEXT NOT NULL DEFAULT '',
    acceptance TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL DEFAULT '',
    updated_at TEXT NOT NULL DEFAULT ''
);

CREATE TABLE roadmap_deps (
    item_id TEXT NOT NULL REFERENCES roadmap(id) ON DELETE CASCADE,
    depends_on_id TEXT NOT NULL REFERENCES roadmap(id) ON DELETE CASCADE,
    PRIMARY KEY (item_id, depends_on_id)
);

CREATE TABLE tech_debt (
    seq INTEGER PRIMARY KEY,
    id TEXT UNIQUE NOT NULL,
    area TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('refactor','architecture','perf','test_infra','dependency','docs','dx')),
    severity TEXT NOT NULL CHECK (severity IN ('critical','high','medium','low')),
    priority TEXT NOT NULL DEFAULT 'P2' CHECK (priority IN ('P0','P1','P2','P3')),
    effort TEXT NOT NULL DEFAULT 'M' CHECK (effort IN ('XS','S','M','L','XL')),
    status TEXT NOT NULL CHECK (status IN ('open','in_progress','fixed','deferred','wontfix')),
    feature_id TEXT NOT NULL DEFAULT '',
    target TEXT NOT NULL,
    summary TEXT NOT NULL,
    rationale TEXT NOT NULL DEFAULT '',
    fix_plan TEXT NOT NULL DEFAULT '',
    verification TEXT NOT NULL DEFAULT '',
    fixed_commit TEXT NOT NULL DEFAULT '',
    opened_at TEXT NOT NULL DEFAULT '',
    closed_at TEXT NOT NULL DEFAULT ''
);

CREATE TABLE audit_runs (
    seq INTEGER PRIMARY KEY,
    id TEXT UNIQUE NOT NULL,
    timestamp TEXT NOT NULL,
    milestone_id TEXT NOT NULL DEFAULT '',
    actor TEXT NOT NULL DEFAULT 'agent',
    git_sha TEXT NOT NULL DEFAULT '',
    scope TEXT NOT NULL,
    outcome TEXT NOT NULL CHECK (outcome IN ('pass','partial','fail')),
    gates_json TEXT NOT NULL DEFAULT '[]',
    metrics_json TEXT NOT NULL DEFAULT '{}',
    summary TEXT NOT NULL
);

CREATE INDEX idx_features_area ON features(area);
CREATE INDEX idx_features_status ON features(audit_status);
CREATE INDEX idx_reliability_area ON reliability(area);
CREATE INDEX idx_reliability_status ON reliability(status);
CREATE INDEX idx_performance_area ON performance(area);
CREATE INDEX idx_performance_status ON performance(status);
CREATE INDEX idx_performance_severity ON performance(severity);
CREATE INDEX idx_performance_priority ON performance(priority);
CREATE INDEX idx_bugs_area ON bugs(area);
CREATE INDEX idx_bugs_status ON bugs(status);
CREATE INDEX idx_bugs_severity ON bugs(severity);
CREATE INDEX idx_bugs_priority ON bugs(priority);
CREATE INDEX idx_bugs_triage ON bugs(triage_state);
CREATE INDEX idx_impact_rules_area ON impact_rules(area);
CREATE INDEX idx_roadmap_area ON roadmap(area);
CREATE INDEX idx_roadmap_status ON roadmap(status);
CREATE INDEX idx_roadmap_priority ON roadmap(priority);
CREATE INDEX idx_tech_debt_area ON tech_debt(area);
CREATE INDEX idx_tech_debt_status ON tech_debt(status);
CREATE INDEX idx_tech_debt_priority ON tech_debt(priority);
CREATE INDEX idx_audit_runs_milestone ON audit_runs(milestone_id);

CREATE VIEW v_blocked_roadmap AS
SELECT DISTINCT
    r.id,
    r.area,
    r.title,
    r.status,
    r.priority,
    d.depends_on_id AS blocking_id,
    dep.status AS blocking_status
FROM roadmap r
JOIN roadmap_deps d ON d.item_id = r.id
JOIN roadmap dep ON dep.id = d.depends_on_id
WHERE dep.status != 'shipped';

CREATE VIEW v_triage_queue AS
SELECT
    id,
    audit_ref,
    area,
    severity,
    priority,
    triage_state,
    status,
    feature_id,
    target,
    summary,
    opened_at
FROM bugs
WHERE status != 'fixed'
  AND triage_state IN ('new', 'needs_info')
ORDER BY
    CASE severity WHEN 'critical' THEN 0 WHEN 'high' THEN 1 WHEN 'medium' THEN 2 ELSE 3 END,
    CASE priority WHEN 'P0' THEN 0 WHEN 'P1' THEN 1 WHEN 'P2' THEN 2 ELSE 3 END,
    seq;

CREATE VIEW v_open_work AS
SELECT
    'bug' AS kind,
    id,
    priority,
    severity,
    status,
    area,
    '' AS milestone_id,
    '' AS effort,
    target,
    summary AS title_or_summary,
    CASE WHEN status = 'in_progress' THEN 0 ELSE 1 END AS status_rank,
    CASE priority WHEN 'P0' THEN 0 WHEN 'P1' THEN 1 WHEN 'P2' THEN 2 ELSE 3 END AS priority_rank,
    CASE severity WHEN 'critical' THEN 0 WHEN 'high' THEN 1 WHEN 'medium' THEN 2 ELSE 3 END AS severity_rank
FROM bugs
WHERE status != 'fixed' AND triage_state NOT IN ('duplicate', 'wontfix')
UNION ALL
SELECT
    'perf' AS kind,
    id,
    priority,
    severity,
    status,
    area,
    '' AS milestone_id,
    '' AS effort,
    target,
    summary AS title_or_summary,
    CASE WHEN status = 'in_progress' THEN 0 ELSE 1 END AS status_rank,
    CASE priority WHEN 'P0' THEN 0 WHEN 'P1' THEN 1 WHEN 'P2' THEN 2 ELSE 3 END AS priority_rank,
    CASE severity WHEN 'critical' THEN 0 WHEN 'high' THEN 1 WHEN 'medium' THEN 2 ELSE 3 END AS severity_rank
FROM performance
WHERE status != 'fixed'
UNION ALL
SELECT
    'debt' AS kind,
    id,
    priority,
    severity,
    status,
    area,
    '' AS milestone_id,
    effort,
    target,
    summary AS title_or_summary,
    CASE WHEN status = 'in_progress' THEN 0 ELSE 1 END AS status_rank,
    CASE priority WHEN 'P0' THEN 0 WHEN 'P1' THEN 1 WHEN 'P2' THEN 2 ELSE 3 END AS priority_rank,
    CASE severity WHEN 'critical' THEN 0 WHEN 'high' THEN 1 WHEN 'medium' THEN 2 ELSE 3 END AS severity_rank
FROM tech_debt
WHERE status NOT IN ('fixed', 'wontfix')
UNION ALL
SELECT
    'roadmap' AS kind,
    r.id,
    r.priority,
    CASE r.priority WHEN 'P0' THEN 'critical' WHEN 'P1' THEN 'high' WHEN 'P2' THEN 'medium' ELSE 'low' END AS severity,
    r.status,
    r.area,
    r.milestone_id,
    r.effort,
    COALESCE(NULLIF(r.milestone_id, ''), r.area) AS target,
    r.title AS title_or_summary,
    CASE WHEN r.status = 'in_progress' THEN 0 ELSE 1 END AS status_rank,
    CASE r.priority WHEN 'P0' THEN 0 WHEN 'P1' THEN 1 WHEN 'P2' THEN 2 ELSE 3 END AS priority_rank,
    CASE r.priority WHEN 'P0' THEN 0 WHEN 'P1' THEN 1 WHEN 'P2' THEN 2 ELSE 3 END AS severity_rank
FROM roadmap r
WHERE r.status IN ('proposed', 'planned', 'in_progress', 'blocked')
  AND NOT EXISTS (SELECT 1 FROM v_blocked_roadmap b WHERE b.id = r.id);

CREATE VIEW v_area_health AS
SELECT
    f.area,
    COUNT(*) AS features_total,
    SUM(CASE WHEN f.audit_status = 'verified' THEN 1 ELSE 0 END) AS features_verified,
    SUM(CASE WHEN f.playwright IN ('partial', 'no') THEN 1 ELSE 0 END) AS playwright_gaps,
    SUM(CASE WHEN f.cli IN ('partial', 'no') THEN 1 ELSE 0 END) AS cli_gaps,
    SUM(CASE WHEN f.mcp IN ('partial', 'no') THEN 1 ELSE 0 END) AS mcp_gaps,
    COALESCE((SELECT COUNT(*) FROM reliability rl WHERE rl.area = f.area AND rl.status = 'pass'), 0) AS reliability_pass,
    COALESCE((SELECT COUNT(*) FROM bugs b WHERE b.area = f.area AND b.status != 'fixed'), 0) AS open_bugs,
    COALESCE((SELECT COUNT(*) FROM performance p WHERE p.area = f.area AND p.status != 'fixed'), 0) AS open_perf,
    COALESCE((SELECT COUNT(*) FROM tech_debt d WHERE d.area = f.area AND d.status NOT IN ('fixed','wontfix')), 0) AS open_debt,
    COALESCE((SELECT COUNT(*) FROM roadmap rm WHERE rm.area = f.area AND rm.status NOT IN ('shipped','dropped')), 0) AS planned_roadmap
FROM features f
GROUP BY f.area
ORDER BY MIN(f.seq);
"""


def _fts5_supported(conn: sqlite3.Connection) -> bool:
    try:
        opts = {row[0] for row in conn.execute("PRAGMA compile_options").fetchall()}
        return "ENABLE_FTS5" in opts
    except sqlite3.Error:
        return False


def _bug_row_tuple(seq: int, item: dict[str, Any]) -> tuple[Any, ...]:
    return (
        seq,
        str(item["id"]),
        str(item.get("audit_ref", "")),
        str(item["area"]),
        str(item["severity"]),
        str(item["category"]),
        str(item["status"]),
        str(item["target"]),
        str(item["summary"]),
        str(item["resolution"]),
        str(item.get("priority", "P2")),
        str(item.get("triage_state", "new")),
        str(item.get("feature_id", "")),
        json.dumps([str(x) for x in item.get("affected_files", [])]),
        str(item.get("repro_steps", "")),
        str(item.get("root_cause", "")),
        str(item.get("regression_test", "")),
        str(item.get("fixed_commit", "")),
        str(item.get("source", "audit")),
        str(item.get("opened_at", "")),
        str(item.get("updated_at", "")),
        str(item.get("closed_at", "")),
    )


def _perf_row_tuple(seq: int, item: dict[str, Any]) -> tuple[Any, ...]:
    return (
        seq,
        str(item["id"]),
        str(item.get("audit_ref", "")),
        str(item["area"]),
        str(item["severity"]),
        str(item["status"]),
        str(item["target"]),
        str(item["summary"]),
        str(item["impact"]),
        str(item["fix_plan"]),
        str(item["verification"]),
        str(item.get("priority", "P2")),
        str(item.get("feature_id", "")),
        str(item.get("baseline_metric", "")),
        str(item.get("target_metric", "")),
        str(item.get("achieved_metric", "")),
        str(item.get("fixed_commit", "")),
        str(item.get("opened_at", "")),
        str(item.get("closed_at", "")),
    )


def _milestone_row_tuple(seq: int, item: dict[str, Any]) -> tuple[Any, ...]:
    return (
        seq,
        str(item["id"]),
        str(item["title"]),
        str(item["kind"]),
        str(item["status"]),
        str(item.get("target_release", "")),
        str(item.get("started_at", "")),
        str(item.get("completed_at", "")),
        str(item.get("exit_criteria", "")),
        str(item.get("summary", "")),
    )


def _roadmap_row_tuple(seq: int, item: dict[str, Any]) -> tuple[Any, ...]:
    return (
        seq,
        str(item["id"]),
        str(item["area"]),
        str(item["title"]),
        str(item["status"]),
        str(item["priority"]),
        str(item.get("effort", "M")),
        str(item.get("milestone_id", "")),
        json.dumps([str(x) for x in item.get("depends_on", [])]),
        str(item.get("promoted_feature_id", "")),
        str(item.get("design_notes", "")),
        str(item.get("acceptance", "")),
        str(item.get("created_at", "")),
        str(item.get("updated_at", "")),
    )


def _tech_debt_row_tuple(seq: int, item: dict[str, Any]) -> tuple[Any, ...]:
    return (
        seq,
        str(item["id"]),
        str(item["area"]),
        str(item["kind"]),
        str(item["severity"]),
        str(item.get("priority", "P2")),
        str(item.get("effort", "M")),
        str(item["status"]),
        str(item.get("feature_id", "")),
        str(item["target"]),
        str(item["summary"]),
        str(item.get("rationale", "")),
        str(item.get("fix_plan", "")),
        str(item.get("verification", "")),
        str(item.get("fixed_commit", "")),
        str(item.get("opened_at", "")),
        str(item.get("closed_at", "")),
    )


def _audit_run_row_tuple(seq: int, item: dict[str, Any]) -> tuple[Any, ...]:
    return (
        seq,
        str(item["id"]),
        str(item["timestamp"]),
        str(item.get("milestone_id", "")),
        str(item.get("actor", "agent")),
        str(item.get("git_sha", "")),
        str(item["scope"]),
        str(item["outcome"]),
        json.dumps(item.get("gates", [])),
        json.dumps(item.get("metrics", {})),
        str(item["summary"]),
    )


def _load_and_validate_impact_map(
    repo_root: pathlib.Path,
    parsed: dict[str, dict[str, Any]],
) -> tuple[list[dict[str, Any]], list[str]]:
    """Load and validate `scorecard/impact_map.toml` against parsed feature IDs."""
    impact_file = repo_root / "scorecard" / IMPACT_MAP_FILE
    if not impact_file.is_file():
        return [], []

    errors: list[str] = []
    with impact_file.open("rb") as f:
        doc = tomllib.load(f)

    valid_feature_ids = {str(item["id"]) for item in parsed["features"]["item"]}
    rules = doc.get("rule", [])
    seen_ids: set[str] = set()
    validated: list[dict[str, Any]] = []

    for idx, rule in enumerate(rules):
        ctx = f"{IMPACT_MAP_FILE}[[{idx}]]"
        rule_id = str(rule.get("id", "")).strip()
        if not rule_id:
            errors.append(f"{ctx}: missing 'id'")
        elif rule_id in seen_ids:
            errors.append(f"{ctx}: duplicate rule id {rule_id!r}")
        seen_ids.add(rule_id)

        area = str(rule.get("area", "")).strip()
        if area not in gs.AREA_LABELS:
            errors.append(f"{ctx}: unknown area {area!r}")

        feature_ids = [str(v).strip() for v in rule.get("feature_ids", []) if str(v).strip()]
        if not feature_ids:
            errors.append(f"{ctx}: 'feature_ids' must be non-empty")
        for fid in feature_ids:
            if fid not in valid_feature_ids:
                errors.append(f"{ctx}: unknown feature_id {fid!r}")

        paths = [str(v).strip() for v in rule.get("paths", []) if str(v).strip()]
        if not paths:
            errors.append(f"{ctx}: 'paths' must be non-empty")

        validated.append(
            {
                "id": rule_id,
                "area": area,
                "feature_ids": feature_ids,
                "paths": paths,
                "rust_crates": [str(v).strip() for v in rule.get("rust_crates", []) if str(v).strip()],
                "vitest_filters": [str(v).strip() for v in rule.get("vitest_filters", []) if str(v).strip()],
                "playwright_specs": [str(v).strip() for v in rule.get("playwright_specs", []) if str(v).strip()],
            }
        )

    return validated, errors


def _db_path(repo_root: pathlib.Path) -> pathlib.Path:
    return repo_root / "scorecard" / "scorecard.db"


def _toml_str(value: str) -> str:
    """Format a Python string as a valid single-line TOML basic string."""
    out = ['"']
    for ch in value:
        if ch == "\\":
            out.append("\\\\")
        elif ch == '"':
            out.append('\\"')
        elif ch == "\n":
            out.append("\\n")
        elif ch == "\r":
            out.append("\\r")
        elif ch == "\t":
            out.append("\\t")
        elif ord(ch) < 0x20 or ord(ch) == 0x7F:
            out.append(f"\\u{ord(ch):04x}")
        else:
            out.append(ch)
    out.append('"')
    return "".join(out)


def _toml_value(value: Any) -> str:
    if isinstance(value, list):
        return "[" + ", ".join(_toml_str(str(v)) for v in value) + "]"
    return _toml_str(str(value))


def _serialize_toml(
    kind: str,
    meta: dict[str, Any],
    items: list[dict[str, Any]],
) -> str:
    lines = [
        f"schema_version = {int(meta.get('schema_version', 1))}",
        f"last_updated = {_toml_str(str(meta['last_updated']))}",
    ]
    if meta.get("audit_wave"):
        lines.append(f"audit_wave = {_toml_str(str(meta['audit_wave']))}")
    if not items:
        lines.append("item = []")
    else:
        for item in items:
            lines.append("")
            lines.append("[[item]]")
            if kind == "bugs":
                for field in BUG_CORE_FIELDS:
                    lines.append(f"{field} = {_toml_str(str(item.get(field, '')))}")
                for field in BUG_EXTRA_FIELDS:
                    val = item.get(field)
                    if isinstance(val, list) and val:
                        lines.append(f"{field} = {_toml_value(val)}")
                    elif isinstance(val, str) and val != "":
                        if field == "priority" and val == "P2":
                            continue
                        if field == "triage_state" and val == "new":
                            continue
                        if field == "source" and val == "audit":
                            continue
                        lines.append(f"{field} = {_toml_str(val)}")
            elif kind == "performance":
                for field in PERFORMANCE_CORE_FIELDS:
                    lines.append(f"{field} = {_toml_str(str(item.get(field, '')))}")
                for field in PERFORMANCE_EXTRA_FIELDS:
                    val = item.get(field)
                    if isinstance(val, str) and val != "":
                        if field == "priority" and val == "P2":
                            continue
                        lines.append(f"{field} = {_toml_str(val)}")
            else:
                fields = TABLE_FIELDS[kind]
                for field in fields:
                    val = item.get(field, [] if field == "depends_on" else "")
                    lines.append(f"{field} = {_toml_value(val)}")
    lines.append("")
    return "\n".join(lines)


def _expected_meta_rows(parsed: dict[str, dict[str, Any]]) -> list[tuple[str, int, str, str]]:
    sources = list(TOML_FILES.keys())
    for opt in OPTIONAL_TOML_FILES:
        if parsed.get(opt, {}).get("_present"):
            sources.append(opt)
    if parsed.get("audit_runs", {}).get("_present"):
        sources.append("audit_runs")
    return [
        (
            source,
            int(parsed[source].get("schema_version", 1)),
            str(parsed[source]["last_updated"]),
            str(parsed[source].get("audit_wave", "")),
        )
        for source in sorted(sources)
    ]


def _db_matches_parsed(
    db_file: pathlib.Path,
    parsed: dict[str, dict[str, Any]],
    impact_rules: list[dict[str, Any]] | None = None,
) -> tuple[bool, list[str]]:
    """Verify SQLite schema and logical table rows match parsed `scorecard/*` catalogs."""
    mismatches: list[str] = []
    try:
        conn = sqlite3.connect(f"{db_file.resolve().as_uri()}?mode=ro", uri=True)
        try:
            ver = conn.execute("PRAGMA user_version").fetchone()[0]
            if ver != SCHEMA_USER_VERSION:
                mismatches.append(f"user_version={ver} (expected {SCHEMA_USER_VERSION})")
                return False, mismatches
            tables = {
                row[0]
                for row in conn.execute(
                    "SELECT name FROM sqlite_master WHERE type='table'"
                ).fetchall()
            }
            required = {
                "meta",
                "features",
                "reliability",
                "performance",
                "bugs",
                "impact_rules",
                "impact_rule_features",
                "impact_rule_paths",
                "milestones",
                "roadmap",
                "roadmap_deps",
                "tech_debt",
                "audit_runs",
            }
            if not required <= tables:
                missing = sorted(required - tables)
                mismatches.append(f"missing tables: {missing}")
                return False, mismatches

            expected_meta = _expected_meta_rows(parsed)
            actual_meta = conn.execute(
                "SELECT source, schema_version, last_updated, audit_wave FROM meta ORDER BY source"
            ).fetchall()
            if actual_meta != expected_meta:
                mismatches.append("meta table out of sync")

            for source in ("features", "reliability"):
                fields = TABLE_FIELDS[source]
                cols = ", ".join(["seq", *fields])
                expected_rows = [
                    tuple([seq, *(str(item[f]) for f in fields)])
                    for seq, item in enumerate(parsed[source]["item"], start=1)
                ]
                actual_rows = conn.execute(
                    f"SELECT {cols} FROM {source} ORDER BY seq"
                ).fetchall()
                if actual_rows != expected_rows:
                    mismatches.append(
                        f"{source} table out of sync ({len(actual_rows)} vs {len(expected_rows)} rows)"
                    )

            expected_bugs = [_bug_row_tuple(seq, item) for seq, item in enumerate(parsed["bugs"]["item"], start=1)]
            actual_bugs = conn.execute(
                """
                SELECT seq, id, audit_ref, area, severity, category, status, target, summary, resolution,
                       priority, triage_state, feature_id, affected_files_json, repro_steps, root_cause,
                       regression_test, fixed_commit, source, opened_at, updated_at, closed_at
                FROM bugs ORDER BY seq
                """
            ).fetchall()
            if actual_bugs != expected_bugs:
                mismatches.append(f"bugs table out of sync ({len(actual_bugs)} vs {len(expected_bugs)} rows)")

            expected_perf = [_perf_row_tuple(seq, item) for seq, item in enumerate(parsed["performance"]["item"], start=1)]
            actual_perf = conn.execute(
                """
                SELECT seq, id, audit_ref, area, severity, status, target, summary, impact, fix_plan, verification,
                       priority, feature_id, baseline_metric, target_metric, achieved_metric, fixed_commit,
                       opened_at, closed_at
                FROM performance ORDER BY seq
                """
            ).fetchall()
            if actual_perf != expected_perf:
                mismatches.append(f"performance table out of sync ({len(actual_perf)} vs {len(expected_perf)} rows)")

            expected_ms = [_milestone_row_tuple(seq, item) for seq, item in enumerate(parsed["milestones"]["item"], start=1)]
            actual_ms = conn.execute(
                "SELECT seq, id, title, kind, status, target_release, started_at, completed_at, exit_criteria, summary FROM milestones ORDER BY seq"
            ).fetchall()
            if actual_ms != expected_ms:
                mismatches.append(f"milestones table out of sync ({len(actual_ms)} vs {len(expected_ms)} rows)")

            expected_rm = [_roadmap_row_tuple(seq, item) for seq, item in enumerate(parsed["roadmap"]["item"], start=1)]
            actual_rm = conn.execute(
                """
                SELECT seq, id, area, title, status, priority, effort, milestone_id, depends_on_json,
                       promoted_feature_id, design_notes, acceptance, created_at, updated_at
                FROM roadmap ORDER BY seq
                """
            ).fetchall()
            if actual_rm != expected_rm:
                mismatches.append(f"roadmap table out of sync ({len(actual_rm)} vs {len(expected_rm)} rows)")

            expected_debt = [_tech_debt_row_tuple(seq, item) for seq, item in enumerate(parsed["tech_debt"]["item"], start=1)]
            actual_debt = conn.execute(
                """
                SELECT seq, id, area, kind, severity, priority, effort, status, feature_id, target, summary,
                       rationale, fix_plan, verification, fixed_commit, opened_at, closed_at
                FROM tech_debt ORDER BY seq
                """
            ).fetchall()
            if actual_debt != expected_debt:
                mismatches.append(f"tech_debt table out of sync ({len(actual_debt)} vs {len(expected_debt)} rows)")

            expected_runs = [_audit_run_row_tuple(seq, item) for seq, item in enumerate(parsed["audit_runs"]["item"], start=1)]
            actual_runs = conn.execute(
                """
                SELECT seq, id, timestamp, milestone_id, actor, git_sha, scope, outcome, gates_json, metrics_json, summary
                FROM audit_runs ORDER BY seq
                """
            ).fetchall()
            if actual_runs != expected_runs:
                mismatches.append(f"audit_runs table out of sync ({len(actual_runs)} vs {len(expected_runs)} rows)")

            if impact_rules is not None:
                expected_imp = [
                    (
                        seq,
                        rule["id"],
                        rule["area"],
                        json.dumps(rule["feature_ids"]),
                        json.dumps(rule["paths"]),
                        json.dumps(rule["rust_crates"]),
                        json.dumps(rule["vitest_filters"]),
                        json.dumps(rule["playwright_specs"]),
                    )
                    for seq, rule in enumerate(impact_rules, start=1)
                ]
                actual_imp = conn.execute(
                    "SELECT seq, id, area, feature_ids_json, paths_json, rust_crates_json, vitest_filters_json, playwright_specs_json FROM impact_rules ORDER BY seq"
                ).fetchall()
                if actual_imp != expected_imp:
                    mismatches.append(
                        f"impact_rules table out of sync ({len(actual_imp)} vs {len(expected_imp)} rows)"
                    )
        finally:
            conn.close()
    except sqlite3.Error as exc:
        mismatches.append(f"sqlite error: {exc}")
        return False, mismatches

    return len(mismatches) == 0, mismatches


def _needs_rebuild(repo_root: pathlib.Path, db_file: pathlib.Path) -> bool:
    if not db_file.is_file():
        return True
    try:
        db_mtime = db_file.stat().st_mtime
        scorecard_dir = repo_root / "scorecard"
        tracked = [scorecard_dir / fname for fname in TOML_FILES.values()]
        for opt in (*OPTIONAL_TOML_FILES.values(), IMPACT_MAP_FILE, AUDIT_LOG_FILE):
            p = scorecard_dir / opt
            if p.is_file():
                tracked.append(p)
        newest_src = max(p.stat().st_mtime for p in tracked)
    except OSError:
        return True
    try:
        conn = sqlite3.connect(f"{db_file.resolve().as_uri()}?mode=ro", uri=True)
        try:
            ver = conn.execute("PRAGMA user_version").fetchone()[0]
            if ver != SCHEMA_USER_VERSION:
                return True
            tables = {
                row[0]
                for row in conn.execute(
                    "SELECT name FROM sqlite_master WHERE type='table'"
                ).fetchall()
            }
            required = {
                "meta",
                "features",
                "reliability",
                "performance",
                "bugs",
                "impact_rules",
                "milestones",
                "roadmap",
                "tech_debt",
                "audit_runs",
            }
            if not required <= tables:
                return True
            meta_sources = {
                row[0] for row in conn.execute("SELECT source FROM meta").fetchall()
            }
            expected_sources = set(TOML_FILES.keys())
            for opt_key, opt_fname in OPTIONAL_TOML_FILES.items():
                if (scorecard_dir / opt_fname).is_file():
                    expected_sources.add(opt_key)
            if (scorecard_dir / AUDIT_LOG_FILE).is_file():
                expected_sources.add("audit_runs")
            if meta_sources != expected_sources:
                return True
            if not (scorecard_dir / IMPACT_MAP_FILE).is_file():
                if conn.execute("SELECT 1 FROM impact_rules LIMIT 1").fetchone():
                    return True
        finally:
            conn.close()
    except sqlite3.Error:
        return True
    if newest_src > db_mtime:
        # On fresh clones / checkouts, TOML mtimes may exceed db_mtime even when
        # the tracked database already matches the TOMLs. Avoid dirtying git status.
        parsed, errors = gs.load_and_validate(repo_root)
        if errors:
            return True
        impact_rules, imp_errors = _load_and_validate_impact_map(repo_root, parsed)
        if imp_errors:
            return True
        matches, _ = _db_matches_parsed(db_file, parsed, impact_rules)
        return not matches
    return False


def _populate_search_fts(conn: sqlite3.Connection, parsed: dict[str, dict[str, Any]]) -> None:
    if not _fts5_supported(conn):
        return
    conn.execute(
        "CREATE VIRTUAL TABLE search_fts USING fts5(kind, id, area, status, title, body, tokenize='porter unicode61')"
    )
    fts_rows: list[tuple[str, str, str, str, str, str]] = []
    for f in parsed["features"]["item"]:
        fts_rows.append(("feature", str(f["id"]), str(f["area"]), str(f["audit_status"]), str(f["feature"]), str(f["notes"])))
    for r in parsed["reliability"]["item"]:
        fts_rows.append(("reliability", str(r["id"]), str(r["area"]), str(r["status"]), str(r["control"]), f"{r['target']} {r['evidence']} {r['notes']}"))
    for b in parsed["bugs"]["item"]:
        body = " ".join(filter(None, [str(b.get("audit_ref", "")), str(b["target"]), str(b.get("root_cause", "")), str(b.get("repro_steps", "")), str(b["resolution"])]))
        fts_rows.append(("bug", str(b["id"]), str(b["area"]), str(b["status"]), str(b["summary"]), body))
    for p in parsed["performance"]["item"]:
        body = " ".join(filter(None, [str(p.get("audit_ref", "")), str(p["target"]), str(p["impact"]), str(p["fix_plan"]), str(p["verification"])]))
        fts_rows.append(("perf", str(p["id"]), str(p["area"]), str(p["status"]), str(p["summary"]), body))
    for ms in parsed["milestones"]["item"]:
        fts_rows.append(("milestone", str(ms["id"]), "quality_ci", str(ms["status"]), str(ms["title"]), f"{ms.get('target_release', '')} {ms.get('exit_criteria', '')} {ms.get('summary', '')}"))
    for rm in parsed["roadmap"]["item"]:
        fts_rows.append(("roadmap", str(rm["id"]), str(rm["area"]), str(rm["status"]), str(rm["title"]), f"{rm.get('design_notes', '')} {rm.get('acceptance', '')}"))
    for d in parsed["tech_debt"]["item"]:
        fts_rows.append(("debt", str(d["id"]), str(d["area"]), str(d["status"]), str(d["summary"]), f"{d['target']} {d.get('rationale', '')} {d.get('fix_plan', '')} {d.get('verification', '')}"))
    for run in parsed["audit_runs"]["item"]:
        fts_rows.append(("audit_run", str(run["id"]), "quality_ci", str(run["outcome"]), str(run["scope"]), str(run["summary"])))
    conn.executemany(
        "INSERT INTO search_fts (kind, id, area, status, title, body) VALUES (?, ?, ?, ?, ?, ?)",
        fts_rows,
    )


def _populate_db(
    conn: sqlite3.Connection,
    parsed: dict[str, dict[str, Any]],
    impact_rules: list[dict[str, Any]] | None = None,
) -> None:
    conn.executescript(SCHEMA_SQL)
    conn.execute(f"PRAGMA user_version = {SCHEMA_USER_VERSION}")

    for source, ver, updated, wave in _expected_meta_rows(parsed):
        conn.execute(
            "INSERT INTO meta (source, schema_version, last_updated, audit_wave) VALUES (?, ?, ?, ?)",
            (source, ver, updated, wave),
        )

    for source in ("features", "reliability"):
        doc = parsed[source]
        fields = TABLE_FIELDS[source]
        cols = ", ".join(["seq", *fields])
        placeholders = ", ".join(["?"] * (1 + len(fields)))
        sql = f"INSERT INTO {source} ({cols}) VALUES ({placeholders})"
        rows = [
            tuple([seq, *(str(item[f]) for f in fields)])
            for seq, item in enumerate(doc["item"], start=1)
        ]
        conn.executemany(sql, rows)

    conn.executemany(
        """
        INSERT INTO bugs (
            seq, id, audit_ref, area, severity, category, status, target, summary, resolution,
            priority, triage_state, feature_id, affected_files_json, repro_steps, root_cause,
            regression_test, fixed_commit, source, opened_at, updated_at, closed_at
        ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        """,
        [_bug_row_tuple(seq, item) for seq, item in enumerate(parsed["bugs"]["item"], start=1)],
    )

    conn.executemany(
        """
        INSERT INTO performance (
            seq, id, audit_ref, area, severity, status, target, summary, impact, fix_plan, verification,
            priority, feature_id, baseline_metric, target_metric, achieved_metric, fixed_commit,
            opened_at, closed_at
        ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        """,
        [_perf_row_tuple(seq, item) for seq, item in enumerate(parsed["performance"]["item"], start=1)],
    )

    if impact_rules:
        conn.executemany(
            """
            INSERT INTO impact_rules (
                seq, id, area, feature_ids_json, paths_json,
                rust_crates_json, vitest_filters_json, playwright_specs_json
            ) VALUES (?, ?, ?, ?, ?, ?, ?, ?)
            """,
            [
                (
                    seq,
                    rule["id"],
                    rule["area"],
                    json.dumps(rule["feature_ids"]),
                    json.dumps(rule["paths"]),
                    json.dumps(rule["rust_crates"]),
                    json.dumps(rule["vitest_filters"]),
                    json.dumps(rule["playwright_specs"]),
                )
                for seq, rule in enumerate(impact_rules, start=1)
            ],
        )
        rule_features: list[tuple[str, str]] = []
        rule_paths: list[tuple[str, str]] = []
        for rule in impact_rules:
            for fid in dict.fromkeys(rule["feature_ids"]):
                rule_features.append((rule["id"], fid))
            for pat in dict.fromkeys(rule["paths"]):
                rule_paths.append((rule["id"], pat))
        conn.executemany(
            "INSERT INTO impact_rule_features (rule_id, feature_id) VALUES (?, ?)",
            rule_features,
        )
        conn.executemany(
            "INSERT INTO impact_rule_paths (rule_id, pattern) VALUES (?, ?)",
            rule_paths,
        )

    conn.executemany(
        """
        INSERT INTO milestones (
            seq, id, title, kind, status, target_release, started_at, completed_at, exit_criteria, summary
        ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        """,
        [_milestone_row_tuple(seq, item) for seq, item in enumerate(parsed["milestones"]["item"], start=1)],
    )

    conn.executemany(
        """
        INSERT INTO roadmap (
            seq, id, area, title, status, priority, effort, milestone_id, depends_on_json,
            promoted_feature_id, design_notes, acceptance, created_at, updated_at
        ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        """,
        [_roadmap_row_tuple(seq, item) for seq, item in enumerate(parsed["roadmap"]["item"], start=1)],
    )
    dep_rows = [
        (str(item["id"]), str(dep))
        for item in parsed["roadmap"]["item"]
        for dep in dict.fromkeys(item.get("depends_on", []))
    ]
    if dep_rows:
        conn.executemany("INSERT INTO roadmap_deps (item_id, depends_on_id) VALUES (?, ?)", dep_rows)

    conn.executemany(
        """
        INSERT INTO tech_debt (
            seq, id, area, kind, severity, priority, effort, status, feature_id, target, summary,
            rationale, fix_plan, verification, fixed_commit, opened_at, closed_at
        ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        """,
        [_tech_debt_row_tuple(seq, item) for seq, item in enumerate(parsed["tech_debt"]["item"], start=1)],
    )

    conn.executemany(
        """
        INSERT INTO audit_runs (
            seq, id, timestamp, milestone_id, actor, git_sha, scope, outcome, gates_json, metrics_json, summary
        ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        """,
        [_audit_run_row_tuple(seq, item) for seq, item in enumerate(parsed["audit_runs"]["item"], start=1)],
    )

    _populate_search_fts(conn, parsed)


def ensure_db(repo_root: pathlib.Path, *, force: bool = False) -> pathlib.Path:
    """Ensure `scorecard/scorecard.db` exists and matches `scorecard/*` catalogs."""
    repo_root = repo_root.resolve()
    db_file = _db_path(repo_root)
    if not force and not _needs_rebuild(repo_root, db_file):
        return db_file

    parsed, errors = gs.load_and_validate(repo_root)
    impact_rules, imp_errors = ([], []) if errors else _load_and_validate_impact_map(repo_root, parsed)
    all_errors = [*errors, *imp_errors]
    if all_errors:
        raise RuntimeError("Invalid scorecard TOML:\n  - " + "\n  - ".join(all_errors))

    db_dir = db_file.parent
    db_dir.mkdir(parents=True, exist_ok=True)
    fd, tmp_name = tempfile.mkstemp(dir=db_dir, prefix="scorecard-", suffix=".db.tmp")
    os.close(fd)
    tmp_path = pathlib.Path(tmp_name)
    try:
        conn = sqlite3.connect(tmp_path)
        try:
            _populate_db(conn, parsed, impact_rules)
            conn.commit()
        finally:
            conn.close()
        os.chmod(tmp_path, 0o644)
        os.replace(tmp_path, db_file)
    except Exception:
        tmp_path.unlink(missing_ok=True)
        raise
    return db_file


@contextlib.contextmanager
def _connect_ro(db_file: pathlib.Path) -> Iterator[sqlite3.Connection]:
    conn = sqlite3.connect(f"{db_file.resolve().as_uri()}?mode=ro", uri=True)
    try:
        conn.row_factory = sqlite3.Row
        conn.execute("PRAGMA query_only = ON")
        yield conn
    finally:
        conn.close()


def _print_table(headers: list[str], rows: list[tuple[Any, ...]]) -> None:
    if not rows:
        print("(0 rows)")
        return
    str_rows = [[("" if v is None else str(v)) for v in row] for row in rows]
    widths = [
        max([len(h), *(len(r[i]) for r in str_rows)]) for i, h in enumerate(headers)
    ]
    fmt = "  ".join(f"{{:<{w}}}" for w in widths)
    print(fmt.format(*headers))
    print(fmt.format(*("-" * w for w in widths)))
    for row in str_rows:
        print(fmt.format(*row))


def _truncate(text: str, max_len: int = 80) -> str:
    return (text[: max_len - 3] + "...") if len(text) > max_len else text


def _fetch_meta_summary(conn: sqlite3.Connection) -> sqlite3.Row | None:
    """Return canonical wave and latest update date across all meta rows."""
    return conn.execute(
        """
        SELECT
            COALESCE(
                (SELECT audit_wave FROM meta WHERE source = 'features' AND audit_wave != ''),
                (SELECT audit_wave FROM meta WHERE audit_wave != '' LIMIT 1),
                ''
            ) AS audit_wave,
            MAX(last_updated) AS last_updated
        FROM meta
        """
    ).fetchone()


def _cmd_sync(args: argparse.Namespace) -> int:
    db_file = ensure_db(args.repo_root, force=True)
    with _connect_ro(db_file) as conn:
        counts = {
            table: conn.execute(f"SELECT COUNT(*) FROM {table}").fetchone()[0]
            for table in (
                "features",
                "reliability",
                "performance",
                "bugs",
                "impact_rules",
                "milestones",
                "roadmap",
                "tech_debt",
                "audit_runs",
            )
        }
        wave_row = _fetch_meta_summary(conn)
    payload = {
        "db_path": str(db_file),
        "audit_wave": wave_row["audit_wave"] if wave_row else "",
        "last_updated": wave_row["last_updated"] if wave_row else "",
        "counts": counts,
    }
    if args.json:
        print(json.dumps(payload, indent=2))
    else:
        print(
            f"Synced {db_file} (wave={payload['audit_wave']}, updated={payload['last_updated']}): "
            + ", ".join(f"{k}={v}" for k, v in counts.items())
        )
    return 0


def _cmd_check(args: argparse.Namespace) -> int:
    repo_root = args.repo_root.resolve()
    parsed, errors = gs.load_and_validate(repo_root)
    impact_rules, imp_errors = ([], []) if errors else _load_and_validate_impact_map(repo_root, parsed)
    all_errors = [*errors, *imp_errors]
    if all_errors:
        if args.json:
            print(json.dumps({"ok": False, "errors": all_errors}, indent=2))
        else:
            print("Invalid scorecard TOML:\n  - " + "\n  - ".join(all_errors), file=sys.stderr)
        return 1

    db_file = _db_path(repo_root)
    rel_db = db_file.relative_to(repo_root).as_posix()
    if not db_file.is_file():
        msg = f"{rel_db} is out of date; run 'python3 build-scripts/scorecard_db.py sync'"
        if args.json:
            print(json.dumps({"ok": False, "db_path": str(db_file), "errors": [msg]}, indent=2))
        else:
            print(msg, file=sys.stderr)
        return 1

    matches, mismatches = _db_matches_parsed(db_file, parsed, impact_rules)
    if not matches:
        detail = f" ({'; '.join(mismatches)})" if mismatches else ""
        msg = f"{rel_db} is out of date; run 'python3 build-scripts/scorecard_db.py sync'{detail}"
        if args.json:
            print(json.dumps({"ok": False, "db_path": str(db_file), "errors": [msg]}, indent=2))
        else:
            print(msg, file=sys.stderr)
        return 1

    if args.json:
        print(json.dumps({"ok": True, "db_path": str(db_file)}, indent=2))
    else:
        print(f"{rel_db} is up to date.")
    return 0


def _cmd_summary(args: argparse.Namespace) -> int:
    db_file = ensure_db(args.repo_root)
    with _connect_ro(db_file) as conn:
        wave_row = _fetch_meta_summary(conn)
        bugs_by_status = dict(
            conn.execute("SELECT status, COUNT(*) FROM bugs GROUP BY status").fetchall()
        )
        bugs_open_sev = dict(
            conn.execute(
                "SELECT severity, COUNT(*) FROM bugs WHERE status != 'fixed' GROUP BY severity"
            ).fetchall()
        )
        perf_by_status = dict(
            conn.execute("SELECT status, COUNT(*) FROM performance GROUP BY status").fetchall()
        )
        rel_by_status = dict(
            conn.execute("SELECT status, COUNT(*) FROM reliability GROUP BY status").fetchall()
        )
        feat_by_status = dict(
            conn.execute("SELECT audit_status, COUNT(*) FROM features GROUP BY audit_status").fetchall()
        )
        roadmap_by_status = dict(
            conn.execute("SELECT status, COUNT(*) FROM roadmap GROUP BY status").fetchall()
        )
        debt_by_status = dict(
            conn.execute("SELECT status, COUNT(*) FROM tech_debt GROUP BY status").fetchall()
        )
        areas = conn.execute("SELECT * FROM v_area_health").fetchall()

    area_rows = [dict(r) for r in areas]
    payload = {
        "audit_wave": wave_row["audit_wave"] if wave_row else "",
        "last_updated": wave_row["last_updated"] if wave_row else "",
        "bugs_by_status": bugs_by_status,
        "bugs_non_fixed_by_severity": bugs_open_sev,
        "performance_by_status": perf_by_status,
        "reliability_by_status": rel_by_status,
        "features_by_audit_status": feat_by_status,
        "roadmap_by_status": roadmap_by_status,
        "tech_debt_by_status": debt_by_status,
        "areas": area_rows,
    }
    if args.json:
        print(json.dumps(payload, indent=2))
        return 0

    print(f"Scorecard ({payload['audit_wave']}, updated {payload['last_updated']})")
    print(f"  Bugs:        {bugs_by_status} (non-fixed severity: {bugs_open_sev or {}})")
    print(f"  Performance: {perf_by_status}")
    print(f"  Reliability: {rel_by_status}")
    print(f"  Features:    {feat_by_status}")
    if roadmap_by_status:
        print(f"  Roadmap:     {roadmap_by_status}")
    if debt_by_status:
        print(f"  Tech Debt:   {debt_by_status}")
    print()
    _print_table(
        ["Area", "Feat", "Ver", "PW gap", "CLI gap", "MCP gap", "Open bugs", "Open perf", "Debt", "Roadmap"],
        [
            (
                r["area"],
                r["features_total"],
                r["features_verified"],
                r["playwright_gaps"],
                r["cli_gaps"],
                r["mcp_gaps"],
                r["open_bugs"],
                r["open_perf"],
                r["open_debt"],
                r["planned_roadmap"],
            )
            for r in area_rows
        ],
    )
    return 0


def _cmd_open(args: argparse.Namespace) -> int:
    db_file = ensure_db(args.repo_root)
    clauses = ["status != 'fixed'"]
    params: list[Any] = []
    if not args.include_deferred:
        clauses.append("status != 'deferred'")
    if args.area:
        clauses.append("area = ?")
        params.append(args.area)
    if args.severity:
        clauses.append("severity = ?")
        params.append(args.severity)
    where = " AND ".join(clauses)
    sql = f"""
        SELECT * FROM (
            SELECT 'bug' AS kind, id, audit_ref, severity, priority, triage_state, status, area, target, summary
            FROM bugs WHERE {where}
            UNION ALL
            SELECT 'perf' AS kind, id, audit_ref, severity, priority, '' AS triage_state, status, area, target, summary
            FROM performance WHERE {where}
        )
        ORDER BY
            CASE severity WHEN 'critical' THEN 0 WHEN 'high' THEN 1 WHEN 'medium' THEN 2 ELSE 3 END,
            CASE priority WHEN 'P0' THEN 0 WHEN 'P1' THEN 1 WHEN 'P2' THEN 2 ELSE 3 END,
            kind, id
    """
    with _connect_ro(db_file) as conn:
        rows = [dict(r) for r in conn.execute(sql, params * 2).fetchall()]

    if args.json:
        print(json.dumps(rows, indent=2))
        return 0
    if not rows:
        print("No matching non-fixed findings.")
        return 0
    _print_table(
        ["Kind", "ID", "Ref", "Prio", "Severity", "Status", "Area", "Target", "Summary"],
        [
            (
                r["kind"],
                r["id"],
                r["audit_ref"],
                r["priority"],
                r["severity"],
                r["status"],
                r["area"],
                r["target"],
                _truncate(r["summary"]),
            )
            for r in rows
        ],
    )
    return 0


def _cmd_gaps(args: argparse.Namespace) -> int:
    db_file = ensure_db(args.repo_root)
    params: list[Any] = []
    clauses: list[str] = []
    if args.area:
        clauses.append("area = ?")
        params.append(args.area)

    if args.dim:
        dim = args.dim
        if dim == "audit_status":
            clauses.append("audit_status != 'verified'")
        else:
            clauses.append(f"{dim} IN ('partial', 'no')")
    else:
        clauses.append(
            "(audit_status != 'verified' OR gui IN ('partial', 'no') OR cli IN ('partial', 'no') "
            "OR mcp IN ('partial', 'no') OR docs IN ('partial', 'no') OR unit_tests IN ('partial', 'no') "
            "OR playwright IN ('partial', 'no') OR smoke IN ('partial', 'no'))"
        )

    where = "WHERE " + " AND ".join(clauses) if clauses else ""
    sql = f"""
        SELECT id, area, feature, gui, cli, mcp, docs, unit_tests, playwright, smoke, audit_status, notes
        FROM features
        {where}
        ORDER BY seq
    """
    with _connect_ro(db_file) as conn:
        rows = [dict(r) for r in conn.execute(sql, params).fetchall()]

    if args.json:
        print(json.dumps(rows, indent=2))
        return 0
    if not rows:
        print("No matching feature coverage gaps.")
        return 0

    dim_cols = ("gui", "cli", "mcp", "docs", "unit_tests", "playwright", "smoke")
    table_rows = []
    for r in rows:
        if args.dim:
            gap_desc = f"{args.dim}={r[args.dim]}"
        else:
            missing = [f"{c}={r[c]}" for c in dim_cols if r[c] in ("partial", "no")]
            gap_desc = ", ".join(missing) if missing else "-"
        table_rows.append((r["id"], r["area"], r["audit_status"], gap_desc, _truncate(r["feature"], 55)))
    _print_table(["ID", "Area", "Audit", "Gaps", "Feature"], table_rows)
    return 0


def _cmd_show(args: argparse.Namespace) -> int:
    db_file = ensure_db(args.repo_root)
    item_id = args.item_id
    tables = (
        "features",
        "bugs",
        "performance",
        "reliability",
        "impact_rules",
        "milestones",
        "roadmap",
        "tech_debt",
        "audit_runs",
    )
    with _connect_ro(db_file) as conn:
        for table in tables:
            row = conn.execute(
                f"SELECT * FROM {table} WHERE id = ? COLLATE NOCASE", (item_id,)
            ).fetchone()
            if row is not None:
                data = dict(row)
                data.pop("seq", None)
                linked: dict[str, Any] = {}
                if table == "features":
                    linked["impact_rules"] = [
                        r[0]
                        for r in conn.execute(
                            "SELECT rule_id FROM impact_rule_features WHERE feature_id = ?",
                            (data["id"],),
                        ).fetchall()
                    ]
                    linked["open_bugs"] = [
                        r[0]
                        for r in conn.execute(
                            "SELECT id FROM bugs WHERE feature_id = ? AND status != 'fixed'",
                            (data["id"],),
                        ).fetchall()
                    ]
                    linked["open_debt"] = [
                        r[0]
                        for r in conn.execute(
                            "SELECT id FROM tech_debt WHERE feature_id = ? AND status NOT IN ('fixed','wontfix')",
                            (data["id"],),
                        ).fetchall()
                    ]
                elif table == "roadmap":
                    linked["blocked_by"] = [
                        dict(r)
                        for r in conn.execute(
                            "SELECT blocking_id, blocking_status FROM v_blocked_roadmap WHERE id = ?",
                            (data["id"],),
                        ).fetchall()
                    ]
                elif table == "milestones":
                    linked["roadmap_items"] = [
                        dict(r)
                        for r in conn.execute(
                            "SELECT id, status, priority, title FROM roadmap WHERE milestone_id = ? ORDER BY seq",
                            (data["id"],),
                        ).fetchall()
                    ]
                if args.json:
                    payload: dict[str, Any] = {"table": table, "item": data}
                    if any(linked.values()):
                        payload["linked"] = linked
                    print(json.dumps(payload, indent=2))
                else:
                    print(f"[{table}] {data['id']}")
                    for k, v in data.items():
                        if k != "id":
                            print(f"  {k}: {v}")
                    for lk, lv in linked.items():
                        if lv:
                            print(f"  linked.{lk}: {lv}")
                return 0
    print(f"Item not found: {item_id}", file=sys.stderr)
    return 1


def _cmd_brief(args: argparse.Namespace) -> int:
    db_file = ensure_db(args.repo_root)
    with _connect_ro(db_file) as conn:
        wave_row = _fetch_meta_summary(conn)
        active_ms = conn.execute(
            "SELECT id, title, kind, status, target_release FROM milestones WHERE status IN ('active','planned') ORDER BY CASE status WHEN 'active' THEN 0 ELSE 1 END, seq LIMIT 3"
        ).fetchall()
        last_run = conn.execute(
            "SELECT id, timestamp, scope, outcome, git_sha, metrics_json, summary FROM audit_runs ORDER BY seq DESC LIMIT 1"
        ).fetchone()
        open_counts = dict(
            conn.execute(
                "SELECT kind, COUNT(*) FROM v_open_work" + (" WHERE area = ?" if args.area else "") + " GROUP BY kind",
                ([args.area] if args.area else []),
            ).fetchall()
        )
        triage_count = conn.execute(
            "SELECT COUNT(*) FROM v_triage_queue" + (" WHERE area = ?" if args.area else ""),
            ([args.area] if args.area else []),
        ).fetchone()[0]
        gap_count = conn.execute(
            "SELECT COUNT(*) FROM features WHERE (audit_status != 'verified' OR gui IN ('partial','no') OR cli IN ('partial','no') OR mcp IN ('partial','no') OR docs IN ('partial','no') OR unit_tests IN ('partial','no') OR playwright IN ('partial','no') OR smoke IN ('partial','no'))"
            + (" AND area = ?" if args.area else ""),
            ([args.area] if args.area else []),
        ).fetchone()[0]

        next_clauses: list[str] = []
        next_params: list[Any] = []
        if args.area:
            next_clauses.append("area = ?")
            next_params.append(args.area)
        if args.milestone:
            next_clauses.append("milestone_id = ?")
            next_params.append(args.milestone)
        next_where = ("WHERE " + " AND ".join(next_clauses)) if next_clauses else ""
        top_next = [
            dict(r)
            for r in conn.execute(
                f"""
                SELECT kind, id, priority, severity, status, area, target, title_or_summary
                FROM v_open_work
                {next_where}
                ORDER BY priority_rank, severity_rank, status_rank, kind, id
                LIMIT 5
                """,
                next_params,
            ).fetchall()
        ]

    payload = {
        "wave": wave_row["audit_wave"] if wave_row else "",
        "last_updated": wave_row["last_updated"] if wave_row else "",
        "area_filter": args.area or None,
        "milestones": [dict(r) for r in active_ms],
        "latest_audit_run": dict(last_run) if last_run else None,
        "open_work_counts": open_counts,
        "triage_queue_count": triage_count,
        "feature_gap_count": gap_count,
        "next_actions": top_next,
    }
    if args.json:
        print(json.dumps(payload, indent=2))
        return 0

    print(f"Vesta Brief (wave={payload['wave']}, updated={payload['last_updated']}" + (f", area={args.area}" if args.area else "") + ")")
    if payload["milestones"]:
        ms_txt = ", ".join(f"{m['id']}({m['status']})" for m in payload["milestones"])
        print(f"  Milestones:   {ms_txt}")
    if payload["latest_audit_run"]:
        r = payload["latest_audit_run"]
        print(f"  Last Audit:   {r['id']} [{r['outcome']}] {r['scope']} @ {r['timestamp']} - {_truncate(r['summary'], 65)}")
    print(f"  Open Queue:   {open_counts or {'total': 0}} | Triage needed: {triage_count} | Feature gaps: {gap_count}")
    if top_next:
        print("  Next Actions:")
        for item in top_next:
            print(f"    - [{item['priority']}/{item['kind']}] {item['id']} ({item['area']}, {item['status']}): {_truncate(item['title_or_summary'], 68)}")
    return 0


def _cmd_next(args: argparse.Namespace) -> int:
    db_file = ensure_db(args.repo_root)
    clauses: list[str] = []
    params: list[Any] = []
    if args.area:
        clauses.append("area = ?")
        params.append(args.area)
    if args.kind:
        clauses.append("kind = ?")
        params.append(args.kind)
    where = ("WHERE " + " AND ".join(clauses)) if clauses else ""
    params.append(args.limit)
    sql = f"""
        SELECT kind, id, priority, severity, status, area, effort, milestone_id, target, title_or_summary
        FROM v_open_work
        {where}
        ORDER BY priority_rank, severity_rank, status_rank, kind, id
        LIMIT ?
    """
    with _connect_ro(db_file) as conn:
        rows = [dict(r) for r in conn.execute(sql, params).fetchall()]

    if args.json:
        print(json.dumps(rows, indent=2))
        return 0
    if not rows:
        print("No queued open work.")
        return 0
    _print_table(
        ["Kind", "ID", "Prio", "Severity", "Status", "Area", "Target", "Title / Summary"],
        [
            (r["kind"], r["id"], r["priority"], r["severity"], r["status"], r["area"], r["target"], _truncate(r["title_or_summary"], 64))
            for r in rows
        ],
    )
    return 0


def _cmd_triage(args: argparse.Namespace) -> int:
    db_file = ensure_db(args.repo_root)
    clauses: list[str] = []
    params: list[Any] = []
    if args.state:
        clauses.append("triage_state = ?")
        params.append(args.state)
    if args.area:
        clauses.append("area = ?")
        params.append(args.area)
    where = ("WHERE " + " AND ".join(clauses)) if clauses else ""
    sql = f"SELECT * FROM v_triage_queue {where}"
    with _connect_ro(db_file) as conn:
        rows = [dict(r) for r in conn.execute(sql, params).fetchall()]
        if rows:
            extra = {
                r["id"]: (r["repro_steps"], r["root_cause"])
                for r in conn.execute("SELECT id, repro_steps, root_cause FROM bugs WHERE status != 'fixed'").fetchall()
            }
            for row in rows:
                repro, root = extra.get(row["id"], ("", ""))
                missing = [
                    name
                    for name, val in (
                        ("repro", repro),
                        ("root_cause", root),
                        ("feature_id", row["feature_id"]),
                    )
                    if not str(val).strip()
                ]
                row["missing_triage_fields"] = missing

    if args.json:
        print(json.dumps(rows, indent=2))
        return 0
    if not rows:
        print("Triage queue is empty.")
        return 0
    _print_table(
        ["ID", "State", "Prio", "Severity", "Area", "Missing", "Summary"],
        [
            (r["id"], r["triage_state"], r["priority"], r["severity"], r["area"], ",".join(r["missing_triage_fields"]) or "-", _truncate(r["summary"], 60))
            for r in rows
        ],
    )
    return 0


def _cmd_roadmap(args: argparse.Namespace) -> int:
    db_file = ensure_db(args.repo_root)
    clauses: list[str] = []
    params: list[Any] = []
    if args.status:
        clauses.append("r.status = ?")
        params.append(args.status)
    elif not args.include_closed:
        clauses.append("r.status NOT IN ('shipped', 'dropped')")
    if args.area:
        clauses.append("r.area = ?")
        params.append(args.area)
    if args.milestone:
        clauses.append("r.milestone_id = ?")
        params.append(args.milestone)
    if args.blocked:
        clauses.append("EXISTS (SELECT 1 FROM v_blocked_roadmap b WHERE b.id = r.id)")
    where = ("WHERE " + " AND ".join(clauses)) if clauses else ""
    sql = f"""
        SELECT r.id, r.area, r.title, r.status, r.priority, r.effort, r.milestone_id,
               r.depends_on_json, r.promoted_feature_id, r.design_notes, r.acceptance
        FROM roadmap r
        {where}
        ORDER BY CASE r.priority WHEN 'P0' THEN 0 WHEN 'P1' THEN 1 WHEN 'P2' THEN 2 ELSE 3 END, r.seq
    """
    with _connect_ro(db_file) as conn:
        rows = [dict(r) for r in conn.execute(sql, params).fetchall()]
        blocked_map: dict[str, list[str]] = {}
        for br in conn.execute("SELECT id, blocking_id FROM v_blocked_roadmap").fetchall():
            blocked_map.setdefault(br["id"], []).append(br["blocking_id"])
        for row in rows:
            row["depends_on"] = json.loads(row.pop("depends_on_json"))
            row["blocked_by"] = blocked_map.get(row["id"], [])

    if args.json:
        print(json.dumps(rows, indent=2))
        return 0
    if not rows:
        print("No matching roadmap items.")
        return 0
    _print_table(
        ["ID", "Prio", "Effort", "Status", "Area", "Milestone", "Blocked By", "Title"],
        [
            (
                r["id"],
                r["priority"],
                r["effort"],
                r["status"],
                r["area"],
                r["milestone_id"] or "-",
                ",".join(r["blocked_by"]) or "-",
                _truncate(r["title"], 55),
            )
            for r in rows
        ],
    )
    return 0


def _cmd_debt(args: argparse.Namespace) -> int:
    db_file = ensure_db(args.repo_root)
    clauses: list[str] = []
    params: list[Any] = []
    if not args.include_closed:
        clauses.append("status NOT IN ('fixed', 'wontfix')")
    if args.kind:
        clauses.append("kind = ?")
        params.append(args.kind)
    if args.area:
        clauses.append("area = ?")
        params.append(args.area)
    where = ("WHERE " + " AND ".join(clauses)) if clauses else ""
    sql = f"""
        SELECT id, area, kind, severity, priority, effort, status, feature_id, target, summary
        FROM tech_debt
        {where}
        ORDER BY
            CASE priority WHEN 'P0' THEN 0 WHEN 'P1' THEN 1 WHEN 'P2' THEN 2 ELSE 3 END,
            CASE severity WHEN 'critical' THEN 0 WHEN 'high' THEN 1 WHEN 'medium' THEN 2 ELSE 3 END,
            seq
    """
    with _connect_ro(db_file) as conn:
        rows = [dict(r) for r in conn.execute(sql, params).fetchall()]

    if args.json:
        print(json.dumps(rows, indent=2))
        return 0
    if not rows:
        print("No matching technical debt items.")
        return 0
    _print_table(
        ["ID", "Kind", "Prio", "Sev", "Effort", "Status", "Area", "Target", "Summary"],
        [
            (r["id"], r["kind"], r["priority"], r["severity"], r["effort"], r["status"], r["area"], r["target"], _truncate(r["summary"], 55))
            for r in rows
        ],
    )
    return 0


def _cmd_history(args: argparse.Namespace) -> int:
    db_file = ensure_db(args.repo_root)
    clauses: list[str] = []
    params: list[Any] = []
    if args.milestone:
        clauses.append("milestone_id = ?")
        params.append(args.milestone)
    where = ("WHERE " + " AND ".join(clauses)) if clauses else ""
    params.append(args.limit)
    sql = f"SELECT * FROM audit_runs {where} ORDER BY seq DESC LIMIT ?"
    with _connect_ro(db_file) as conn:
        rows = []
        for r in conn.execute(sql, params).fetchall():
            d = dict(r)
            d.pop("seq", None)
            d["gates"] = json.loads(d.pop("gates_json"))
            d["metrics"] = json.loads(d.pop("metrics_json"))
            rows.append(d)

    if args.json:
        print(json.dumps(rows, indent=2))
        return 0
    if not rows:
        print("No audit runs recorded.")
        return 0
    _print_table(
        ["ID", "Timestamp", "Milestone", "Actor", "Outcome", "Scope", "Summary"],
        [
            (r["id"], r["timestamp"], r["milestone_id"] or "-", r["actor"], r["outcome"], r["scope"], _truncate(r["summary"], 60))
            for r in rows
        ],
    )
    return 0


def _cmd_search(args: argparse.Namespace) -> int:
    db_file = ensure_db(args.repo_root)
    query_str = args.text.strip()
    if not query_str:
        print("Search query must not be empty.", file=sys.stderr)
        return 1

    with _connect_ro(db_file) as conn:
        has_fts = bool(
            conn.execute(
                "SELECT 1 FROM sqlite_master WHERE type='table' AND name='search_fts'"
            ).fetchone()
        )
        rows: list[dict[str, Any]] = []
        if has_fts:
            clauses = ["search_fts MATCH ?"]
            params: list[Any] = [query_str]
            if args.kind:
                clauses.append("kind = ?")
                params.append(args.kind)
            if args.area:
                clauses.append("area = ?")
                params.append(args.area)
            params.append(args.limit)
            sql = (
                "SELECT kind, id, area, status, title, snippet(search_fts, 5, '[', ']', '...', 12) AS snippet "
                f"FROM search_fts WHERE {' AND '.join(clauses)} ORDER BY bm25(search_fts) LIMIT ?"
            )
            try:
                rows = [dict(r) for r in conn.execute(sql, params).fetchall()]
            except sqlite3.Error:
                rows = []
        if not rows:
            like_pat = f"%{query_str}%"
            clauses = ["(id LIKE ? OR title LIKE ? OR body LIKE ?)"]
            params = [like_pat, like_pat, like_pat]
            if args.kind:
                clauses.append("kind = ?")
                params.append(args.kind)
            if args.area:
                clauses.append("area = ?")
                params.append(args.area)
            params.append(args.limit)
            table_name = "search_fts" if has_fts else "features"
            if table_name == "search_fts":
                rows = [
                    dict(r)
                    for r in conn.execute(
                        f"SELECT kind, id, area, status, title, substr(body, 1, 90) AS snippet FROM search_fts WHERE {' AND '.join(clauses)} LIMIT ?",
                        params,
                    ).fetchall()
                ]
            else:
                if args.kind and args.kind != "feature":
                    rows = []
                else:
                    feat_clauses = ["(id LIKE ? OR feature LIKE ? OR notes LIKE ?)"]
                    feat_params: list[Any] = [like_pat, like_pat, like_pat]
                    if args.area:
                        feat_clauses.append("area = ?")
                        feat_params.append(args.area)
                    feat_params.append(args.limit)
                    rows = [
                        {
                            "kind": "feature",
                            "id": r["id"],
                            "area": r["area"],
                            "status": r["audit_status"],
                            "title": r["feature"],
                            "snippet": _truncate(r["notes"], 90),
                        }
                        for r in conn.execute(
                            f"SELECT id, area, audit_status, feature, notes FROM features WHERE {' AND '.join(feat_clauses)} LIMIT ?",
                            feat_params,
                        ).fetchall()
                    ]

    if args.json:
        print(json.dumps(rows, indent=2))
        return 0
    if not rows:
        print("No matching records.")
        return 0
    _print_table(
        ["Kind", "ID", "Area", "Status", "Title", "Snippet"],
        [(r["kind"], r["id"], r["area"], r["status"], _truncate(r["title"], 45), _truncate(r["snippet"], 50)) for r in rows],
    )
    return 0


def _cmd_query(args: argparse.Namespace) -> int:
    db_file = ensure_db(args.repo_root)
    sql = args.sql.strip()
    if not sql:
        print("SQL query must not be empty.", file=sys.stderr)
        return 1
    try:
        with _connect_ro(db_file) as conn:
            cur = conn.execute(sql)
            headers = [desc[0] for desc in cur.description] if cur.description else []
            rows = cur.fetchall()
    except sqlite3.Error as exc:
        print(f"SQL query failed: {exc}", file=sys.stderr)
        return 1

    if args.json:
        print(json.dumps([dict(r) for r in rows], indent=2))
        return 0
    if not headers:
        print("(ok)")
        return 0
    _print_table(headers, [tuple(r) for r in rows])
    return 0


def _path_matches_pattern(path_str: str, pattern: str) -> bool:
    clean = path_str.lstrip("./")
    if pattern.endswith("/**"):
        prefix = pattern[:-2]
        return clean.startswith(prefix)
    return fnmatch.fnmatchcase(clean, pattern)


def _collect_changed_files(repo_root: pathlib.Path, args: argparse.Namespace) -> list[str]:
    if args.files:
        return sorted({f.replace("\\", "/").lstrip("./") for f in args.files if f.strip()})

    changed: set[str] = set()
    if args.staged:
        proc = subprocess.run(
            ["git", "diff", "--cached", "--name-only"],
            cwd=repo_root,
            capture_output=True,
            text=True,
            check=False,
        )
        changed.update(line.strip() for line in proc.stdout.splitlines() if line.strip())
    else:
        proc = subprocess.run(
            ["git", "status", "--porcelain", "-uall"],
            cwd=repo_root,
            capture_output=True,
            text=True,
            check=False,
        )
        for line in proc.stdout.splitlines():
            if len(line) > 3:
                entry = line[3:].strip()
                if " -> " in entry:
                    entry = entry.split(" -> ", 1)[1].strip()
                changed.add(entry.strip('"'))
        if args.since:
            diff_proc = subprocess.run(
                ["git", "diff", "--name-only", f"{args.since}...HEAD"],
                cwd=repo_root,
                capture_output=True,
                text=True,
                check=False,
            )
            changed.update(line.strip() for line in diff_proc.stdout.splitlines() if line.strip())
    return sorted(changed)


def _cmd_impact(args: argparse.Namespace) -> int:
    repo_root = args.repo_root.resolve()
    db_file = ensure_db(repo_root)
    files = _collect_changed_files(repo_root, args)

    with _connect_ro(db_file) as conn:
        rule_rows = conn.execute("SELECT * FROM impact_rules ORDER BY seq").fetchall()
        features_by_id = {
            row["id"]: dict(row)
            for row in conn.execute("SELECT * FROM features ORDER BY seq").fetchall()
        }

    matched_rules: list[dict[str, Any]] = []
    impacted_feature_ids: set[str] = set()
    rust_crates: list[str] = []
    vitest_filters: list[str] = []
    playwright_specs: list[str] = []

    def _extend_unique(dest: list[str], items: list[str]) -> None:
        for item in items:
            if item not in dest:
                dest.append(item)

    for rule in rule_rows:
        patterns = json.loads(rule["paths_json"])
        rule_hits = [f for f in files if any(_path_matches_pattern(f, pat) for pat in patterns)]
        if not rule_hits:
            continue
        fids = json.loads(rule["feature_ids_json"])
        crates = json.loads(rule["rust_crates_json"])
        vfilters = json.loads(rule["vitest_filters_json"])
        pspecs = json.loads(rule["playwright_specs_json"])
        matched_rules.append({"id": rule["id"], "area": rule["area"], "matched_files": rule_hits, "feature_ids": fids})
        impacted_feature_ids.update(fids)
        _extend_unique(rust_crates, crates)
        _extend_unique(vitest_filters, vfilters)
        _extend_unique(playwright_specs, pspecs)

    impacted_features = sorted(
        (features_by_id[fid] for fid in impacted_feature_ids if fid in features_by_id),
        key=lambda f: f["seq"],
    )
    verified_features = [f for f in impacted_features if f["audit_status"] == "verified"]
    verified_gaps = [
        {
            "id": f["id"],
            "feature": f["feature"],
            "missing_surfaces": [
                dim for dim in ("unit_tests", "playwright", "smoke") if f[dim] in ("partial", "no")
            ],
        }
        for f in verified_features
        if any(f[dim] in ("partial", "no") for dim in ("unit_tests", "playwright", "smoke"))
    ]

    recommended_commands: list[list[str]] = []
    if rust_crates:
        cmd = ["cargo", "test", "--locked"]
        for crate in rust_crates:
            cmd.extend(["-p", crate])
        recommended_commands.append(cmd)
    if vitest_filters:
        recommended_commands.append(
            ["npm", "--prefix", "apps/vesta-gui", "test", "--", *vitest_filters]
        )
    if any(f.startswith("apps/vesta-gui/src/lib/i18n/") for f in files):
        recommended_commands.append(["bash", "build-scripts/check-i18n.sh"])
    if playwright_specs:
        recommended_commands.append(
            ["npm", "--prefix", "apps/vesta-gui", "run", "test:browser", "--", *playwright_specs]
        )

    payload = {
        "files": files,
        "matched_rules": matched_rules,
        "impacted_features": [
            {
                "id": f["id"],
                "area": f["area"],
                "audit_status": f["audit_status"],
                "unit_tests": f["unit_tests"],
                "playwright": f["playwright"],
                "smoke": f["smoke"],
                "feature": f["feature"],
            }
            for f in impacted_features
        ],
        "verified_count": len(verified_features),
        "verified_coverage_notes": verified_gaps,
        "rust_crates": rust_crates,
        "vitest_filters": vitest_filters,
        "playwright_specs": playwright_specs,
        "recommended_commands": [" ".join(cmd) for cmd in recommended_commands],
    }

    if args.strict_verified and verified_features and not (rust_crates or vitest_filters or playwright_specs):
        print("Strict verified check failed: no automated test suites mapped for verified features.", file=sys.stderr)
        return 1

    run_failures = 0
    if args.run and recommended_commands:
        for cmd in recommended_commands:
            if not args.playwright and "test:browser" in cmd:
                continue
            proc = subprocess.run(cmd, cwd=repo_root, check=False)
            if proc.returncode != 0:
                run_failures += 1

    if args.json:
        print(json.dumps(payload, indent=2))
        return 1 if run_failures else 0

    if not files:
        print("No changed files detected.")
        return 0

    print(f"Changed files analyzed: {len(files)}")
    if not impacted_features:
        print("No mapped scorecard features impacted.")
        return 0

    print(f"Impacted features: {len(impacted_features)} ({len(verified_features)} verified / solid)")
    _print_table(
        ["ID", "Area", "Audit", "Unit", "PW", "Smoke", "Feature"],
        [
            (
                f["id"],
                f["area"],
                f["audit_status"],
                f["unit_tests"],
                f["playwright"],
                f["smoke"],
                f["feature"],
            )
            for f in impacted_features
        ],
    )
    if verified_gaps:
        print("\nVerified features with non-complete test surfaces (extra care / manual review advised):")
        for g in verified_gaps:
            print(f"  - {g['id']}: {', '.join(g['missing_surfaces'])} -> {g['feature']}")
    if recommended_commands:
        print("\nRecommended re-verification commands:")
        for cmd in recommended_commands:
            print(f"  $ {' '.join(cmd)}")
    return 1 if run_failures else 0


def _atomic_write_text(path: pathlib.Path, content: str) -> None:
    fd, tmp_name = tempfile.mkstemp(dir=path.parent, prefix=f".{path.name}-", suffix=".tmp")
    os.close(fd)
    tmp_path = pathlib.Path(tmp_name)
    try:
        tmp_path.write_text(content, encoding="utf-8")
        os.chmod(tmp_path, 0o644)
        os.replace(tmp_path, path)
    except Exception:
        tmp_path.unlink(missing_ok=True)
        raise


def _catalog_filename(kind: str) -> str:
    if kind in TOML_FILES:
        return TOML_FILES[kind]
    if kind in OPTIONAL_TOML_FILES:
        return OPTIONAL_TOML_FILES[kind]
    raise KeyError(f"Unknown TOML catalog: {kind}")


def _apply_toml_mutation(
    repo_root: pathlib.Path,
    kind: str,
    mutator: Any,
    *,
    wave: str | None = None,
    render: bool = True,
    quiet_render: bool = False,
) -> dict[str, Any]:
    """Validate and apply a mutation to `scorecard/<kind>.toml`, refresh SQLite DB and Markdown."""
    parsed, errors = gs.load_and_validate(repo_root)
    if errors:
        raise RuntimeError("Existing scorecard is invalid:\n  - " + "\n  - ".join(errors))

    doc = parsed[kind]
    today = datetime.date.today().isoformat()
    result_info = mutator(doc["item"], today)

    doc["last_updated"] = today
    if wave:
        doc["audit_wave"] = wave
        for other_kind, other_doc in parsed.items():
            if other_kind in TOML_FILES and other_kind != kind:
                other_doc["audit_wave"] = wave

    new_text = _serialize_toml(kind, doc, doc["item"])
    target_filename = _catalog_filename(kind)

    with tempfile.TemporaryDirectory(prefix="vesta-scorecard-stage-") as tmp:
        stage_root = pathlib.Path(tmp)
        shutil.copytree(repo_root / "scorecard", stage_root / "scorecard")
        shutil.rmtree(stage_root / "scorecard" / ".cache", ignore_errors=True)
        (stage_root / "scorecard" / target_filename).write_text(new_text, encoding="utf-8")
        if wave:
            for other_kind, other_doc in parsed.items():
                if other_kind in TOML_FILES and other_kind != kind:
                    (stage_root / "scorecard" / TOML_FILES[other_kind]).write_text(
                        _serialize_toml(other_kind, other_doc, other_doc["item"]),
                        encoding="utf-8",
                    )
        _, stage_errors = gs.load_and_validate(stage_root)
        if stage_errors:
            raise ValueError("Mutation rejected by scorecard validation:\n  - " + "\n  - ".join(stage_errors))

    scorecard_dir = repo_root / "scorecard"
    _atomic_write_text(scorecard_dir / target_filename, new_text)
    if wave:
        for other_kind, other_doc in parsed.items():
            if other_kind in TOML_FILES and other_kind != kind:
                _atomic_write_text(
                    scorecard_dir / TOML_FILES[other_kind],
                    _serialize_toml(other_kind, other_doc, other_doc["item"]),
                )

    ensure_db(repo_root, force=True)
    if render:
        if quiet_render:
            import io as _io
            with contextlib.redirect_stdout(_io.StringIO()):
                rc = gs.main(["--repo-root", str(repo_root)])
        else:
            rc = gs.main(["--repo-root", str(repo_root)])
        if rc != 0:
            raise RuntimeError("generate_scorecard failed while rendering docs/SCORECARD.md")
    return result_info


def _find_item(items: list[dict[str, Any]], item_id: str, label: str) -> dict[str, Any]:
    for item in items:
        if str(item["id"]).lower() == item_id.lower():
            return item
    raise KeyError(f"{label} ID not found: {item_id}")


def _next_prefixed_id(items: list[dict[str, Any]], prefix: str) -> str:
    highest = 0
    for item in items:
        item_id = str(item.get("id", ""))
        if item_id.startswith(prefix) and item_id[len(prefix) :].isdigit():
            highest = max(highest, int(item_id[len(prefix) :]))
    return f"{prefix}{highest + 1:03d}"


def _cmd_update_bug(args: argparse.Namespace) -> int:
    updates = {
        k: v
        for k, v in {
            "status": args.status,
            "severity": args.severity,
            "category": args.category,
            "area": args.area,
            "target": args.target,
            "summary": args.summary,
            "resolution": args.resolution,
            "priority": args.priority,
            "triage_state": args.triage_state,
            "feature_id": args.feature_id,
            "repro_steps": args.repro_steps,
            "root_cause": args.root_cause,
            "regression_test": args.regression_test,
            "fixed_commit": args.fixed_commit,
        }.items()
        if v is not None
    }
    if args.affected_file is not None:
        updates["affected_files"] = list(args.affected_file)
    if not updates:
        print("No fields specified to update.", file=sys.stderr)
        return 1

    def mutate(items: list[dict[str, Any]], today: str) -> dict[str, Any]:
        target = _find_item(items, args.id, "Bug")
        target.update(updates)
        target["updated_at"] = today
        if updates.get("status") == "fixed" and not target.get("closed_at"):
            target["closed_at"] = today
        return dict(target)

    return _finish_mutation(args, "bugs", mutate)


def _cmd_update_perf(args: argparse.Namespace) -> int:
    updates = {
        k: v
        for k, v in {
            "status": args.status,
            "severity": args.severity,
            "area": args.area,
            "target": args.target,
            "summary": args.summary,
            "impact": args.impact,
            "fix_plan": args.fix_plan,
            "verification": args.verification,
            "priority": args.priority,
            "feature_id": args.feature_id,
            "baseline_metric": args.baseline_metric,
            "target_metric": args.target_metric,
            "achieved_metric": args.achieved_metric,
            "fixed_commit": args.fixed_commit,
        }.items()
        if v is not None
    }
    if not updates:
        print("No fields specified to update.", file=sys.stderr)
        return 1

    def mutate(items: list[dict[str, Any]], today: str) -> dict[str, Any]:
        target = _find_item(items, args.id, "Performance")
        target.update(updates)
        if updates.get("status") == "fixed" and not target.get("closed_at"):
            target["closed_at"] = today
        return dict(target)

    return _finish_mutation(args, "performance", mutate)


def _cmd_update_feature(args: argparse.Namespace) -> int:
    updates = {
        k: v
        for k, v in {
            "feature": args.feature,
            "gui": args.gui,
            "cli": args.cli,
            "mcp": args.mcp,
            "docs": args.docs,
            "unit_tests": args.unit_tests,
            "playwright": args.playwright,
            "smoke": args.smoke,
            "audit_status": args.audit_status,
            "last_audited": args.last_audited,
            "notes": args.notes,
        }.items()
        if v is not None
    }
    if not updates:
        print("No fields specified to update.", file=sys.stderr)
        return 1

    def mutate(items: list[dict[str, Any]], today: str) -> dict[str, Any]:
        target = _find_item(items, args.id, "Feature")
        target.update(updates)
        if args.last_audited is None:
            target["last_audited"] = today
        return dict(target)

    return _finish_mutation(args, "features", mutate)


def _cmd_update_reliability(args: argparse.Namespace) -> int:
    updates = {
        k: v
        for k, v in {
            "area": args.area,
            "control": args.control,
            "status": args.status,
            "target": args.target,
            "evidence": args.evidence,
            "notes": args.notes,
        }.items()
        if v is not None
    }
    if not updates:
        print("No fields specified to update.", file=sys.stderr)
        return 1

    def mutate(items: list[dict[str, Any]], _today: str) -> dict[str, Any]:
        target = _find_item(items, args.id, "Reliability")
        target.update(updates)
        return dict(target)

    return _finish_mutation(args, "reliability", mutate)


def _cmd_add_bug(args: argparse.Namespace) -> int:
    def mutate(items: list[dict[str, Any]], today: str) -> dict[str, Any]:
        new_id = args.id or _next_prefixed_id(items, "AUDIT-")
        entry: dict[str, Any] = {
            "id": new_id,
            "audit_ref": args.audit_ref or "",
            "area": args.area,
            "severity": args.severity,
            "category": args.category,
            "status": args.status,
            "target": args.target,
            "summary": args.summary,
            "resolution": args.resolution,
            "priority": args.priority,
            "triage_state": args.triage_state or ("triaged" if args.status == "fixed" else "new"),
            "feature_id": args.feature_id or "",
            "affected_files": list(args.affected_file or []),
            "repro_steps": args.repro_steps or "",
            "root_cause": args.root_cause or "",
            "regression_test": args.regression_test or "",
            "fixed_commit": args.fixed_commit or "",
            "source": args.source,
            "opened_at": today,
            "updated_at": today,
            "closed_at": today if args.status == "fixed" else "",
        }
        items.append(entry)
        return dict(entry)

    return _finish_mutation(args, "bugs", mutate)


def _cmd_add_perf(args: argparse.Namespace) -> int:
    def mutate(items: list[dict[str, Any]], today: str) -> dict[str, Any]:
        new_id = args.id or _next_prefixed_id(items, "PERF-")
        entry: dict[str, Any] = {
            "id": new_id,
            "audit_ref": args.audit_ref or "",
            "area": args.area,
            "severity": args.severity,
            "status": args.status,
            "target": args.target,
            "summary": args.summary,
            "impact": args.impact,
            "fix_plan": args.fix_plan,
            "verification": args.verification,
            "priority": args.priority,
            "feature_id": args.feature_id or "",
            "baseline_metric": args.baseline_metric or "",
            "target_metric": args.target_metric or "",
            "achieved_metric": args.achieved_metric or "",
            "fixed_commit": args.fixed_commit or "",
            "opened_at": today,
            "closed_at": today if args.status == "fixed" else "",
        }
        items.append(entry)
        return dict(entry)

    return _finish_mutation(args, "performance", mutate)


def _cmd_add_roadmap(args: argparse.Namespace) -> int:
    def mutate(items: list[dict[str, Any]], today: str) -> dict[str, Any]:
        new_id = args.id or _next_prefixed_id(items, "RM-")
        entry: dict[str, Any] = {
            "id": new_id,
            "area": args.area,
            "title": args.title,
            "status": args.status,
            "priority": args.priority,
            "effort": args.effort,
            "milestone_id": args.milestone_id or "",
            "depends_on": list(args.depends_on or []),
            "promoted_feature_id": "",
            "design_notes": args.design_notes or "",
            "acceptance": args.acceptance or "",
            "created_at": today,
            "updated_at": today,
        }
        items.append(entry)
        return dict(entry)

    return _finish_mutation(args, "roadmap", mutate)


def _cmd_update_roadmap(args: argparse.Namespace) -> int:
    updates = {
        k: v
        for k, v in {
            "area": args.area,
            "title": args.title,
            "status": args.status,
            "priority": args.priority,
            "effort": args.effort,
            "milestone_id": args.milestone_id,
            "promoted_feature_id": args.promoted_feature_id,
            "design_notes": args.design_notes,
            "acceptance": args.acceptance,
        }.items()
        if v is not None
    }
    if args.depends_on is not None:
        updates["depends_on"] = list(args.depends_on)
    if not updates:
        print("No fields specified to update.", file=sys.stderr)
        return 1

    def mutate(items: list[dict[str, Any]], today: str) -> dict[str, Any]:
        target = _find_item(items, args.id, "Roadmap")
        target.update(updates)
        target["updated_at"] = today
        return dict(target)

    return _finish_mutation(args, "roadmap", mutate)


def _cmd_promote_roadmap(args: argparse.Namespace) -> int:
    def mutate(items: list[dict[str, Any]], today: str) -> dict[str, Any]:
        target = _find_item(items, args.id, "Roadmap")
        target["status"] = "shipped"
        target["promoted_feature_id"] = args.feature_id
        target["updated_at"] = today
        return dict(target)

    return _finish_mutation(args, "roadmap", mutate)


def _cmd_add_debt(args: argparse.Namespace) -> int:
    def mutate(items: list[dict[str, Any]], today: str) -> dict[str, Any]:
        new_id = args.id or _next_prefixed_id(items, "DEBT-")
        entry: dict[str, Any] = {
            "id": new_id,
            "area": args.area,
            "kind": args.kind,
            "severity": args.severity,
            "priority": args.priority,
            "effort": args.effort,
            "status": args.status,
            "feature_id": args.feature_id or "",
            "target": args.target,
            "summary": args.summary,
            "rationale": args.rationale or "",
            "fix_plan": args.fix_plan or "",
            "verification": args.verification or "",
            "fixed_commit": args.fixed_commit or "",
            "opened_at": today,
            "closed_at": today if args.status == "fixed" else "",
        }
        items.append(entry)
        return dict(entry)

    return _finish_mutation(args, "tech_debt", mutate)


def _cmd_update_debt(args: argparse.Namespace) -> int:
    updates = {
        k: v
        for k, v in {
            "area": args.area,
            "kind": args.kind,
            "severity": args.severity,
            "priority": args.priority,
            "effort": args.effort,
            "status": args.status,
            "feature_id": args.feature_id,
            "target": args.target,
            "summary": args.summary,
            "rationale": args.rationale,
            "fix_plan": args.fix_plan,
            "verification": args.verification,
            "fixed_commit": args.fixed_commit,
        }.items()
        if v is not None
    }
    if not updates:
        print("No fields specified to update.", file=sys.stderr)
        return 1

    def mutate(items: list[dict[str, Any]], today: str) -> dict[str, Any]:
        target = _find_item(items, args.id, "Tech Debt")
        target.update(updates)
        if updates.get("status") in {"fixed", "wontfix"} and not target.get("closed_at"):
            target["closed_at"] = today
        return dict(target)

    return _finish_mutation(args, "tech_debt", mutate)


def _cmd_add_milestone(args: argparse.Namespace) -> int:
    def mutate(items: list[dict[str, Any]], today: str) -> dict[str, Any]:
        entry: dict[str, Any] = {
            "id": args.id,
            "title": args.title,
            "kind": args.kind,
            "status": args.status,
            "target_release": args.target_release or "",
            "started_at": args.started_at or (today if args.status in {"active", "completed"} else ""),
            "completed_at": args.completed_at or (today if args.status == "completed" else ""),
            "exit_criteria": args.exit_criteria or "",
            "summary": args.summary or "",
        }
        items.append(entry)
        return dict(entry)

    return _finish_mutation(args, "milestones", mutate)


def _cmd_update_milestone(args: argparse.Namespace) -> int:
    updates = {
        k: v
        for k, v in {
            "title": args.title,
            "kind": args.kind,
            "status": args.status,
            "target_release": args.target_release,
            "started_at": args.started_at,
            "completed_at": args.completed_at,
            "exit_criteria": args.exit_criteria,
            "summary": args.summary,
        }.items()
        if v is not None
    }
    if not updates:
        print("No fields specified to update.", file=sys.stderr)
        return 1

    def mutate(items: list[dict[str, Any]], today: str) -> dict[str, Any]:
        target = _find_item(items, args.id, "Milestone")
        target.update(updates)
        if updates.get("status") == "completed" and not target.get("completed_at"):
            target["completed_at"] = today
        return dict(target)

    return _finish_mutation(args, "milestones", mutate)


def _cmd_add_audit(args: argparse.Namespace) -> int:
    repo_root = args.repo_root.resolve()
    parsed, errors = gs.load_and_validate(repo_root)
    if errors:
        print("Error: Existing scorecard is invalid:\n  - " + "\n  - ".join(errors), file=sys.stderr)
        return 1

    existing_runs = parsed["audit_runs"]["item"]
    now_utc = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
    today_tag = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%d")
    prefix = f"RUN-{today_tag}-"
    seq_today = 1
    for run in existing_runs:
        rid = str(run.get("id", ""))
        if rid.startswith(prefix) and rid[len(prefix) :].isdigit():
            seq_today = max(seq_today, int(rid[len(prefix) :]) + 1)
    run_id = args.id or f"{prefix}{seq_today:02d}"

    git_sha = args.git_sha or ""
    if git_sha == "HEAD":
        proc = subprocess.run(["git", "rev-parse", "--short", "HEAD"], cwd=repo_root, capture_output=True, text=True, check=False)
        git_sha = proc.stdout.strip() if proc.returncode == 0 else ""

    metrics_dict: dict[str, Any] = {}
    if args.capture_metrics:
        m = gs.compute_metrics(repo_root)
        metrics_dict = {
            "workspace_crates": m.workspace_crates,
            "rust_prod_loc": m.rust_prod_loc,
            "rust_tests": m.rust_tests,
            "prod_unwrap": m.prod_unwrap,
            "prod_expect": m.prod_expect,
            "prod_panic": m.prod_panic,
            "prod_unsafe": m.prod_unsafe,
            "ipc_total": m.ipc_total,
            "ipc_mocked": m.ipc_mocked,
            "mcp_tools": m.mcp_tools,
            "plugin_widgets": m.plugin_widgets,
            "locales": m.locales,
            "vitest_files": m.vitest_files,
            "vitest_cases": m.vitest_cases,
            "playwright_files": m.playwright_files,
            "playwright_test_decls": m.playwright_test_decls,
        }

    entry = {
        "id": run_id,
        "timestamp": now_utc,
        "milestone_id": args.milestone_id or "",
        "actor": args.actor,
        "git_sha": git_sha,
        "scope": args.scope,
        "outcome": args.outcome,
        "gates": list(args.gate or []),
        "metrics": metrics_dict,
        "summary": args.summary,
    }

    log_path = repo_root / "scorecard" / AUDIT_LOG_FILE
    existing_text = log_path.read_text(encoding="utf-8") if log_path.is_file() else ""
    if existing_text and not existing_text.endswith("\n"):
        existing_text += "\n"
    new_text = existing_text + json.dumps(entry, ensure_ascii=False, separators=(",", ":")) + "\n"

    with tempfile.TemporaryDirectory(prefix="vesta-audit-stage-") as tmp:
        stage_root = pathlib.Path(tmp)
        shutil.copytree(repo_root / "scorecard", stage_root / "scorecard")
        shutil.rmtree(stage_root / "scorecard" / ".cache", ignore_errors=True)
        (stage_root / "scorecard" / AUDIT_LOG_FILE).write_text(new_text, encoding="utf-8")
        _, stage_errors = gs.load_and_validate(stage_root)
        if stage_errors:
            print("Error: Audit run rejected:\n  - " + "\n  - ".join(stage_errors), file=sys.stderr)
            return 1

    _atomic_write_text(log_path, new_text)
    ensure_db(repo_root, force=True)
    if not args.no_render:
        if args.json:
            import io as _io
            with contextlib.redirect_stdout(_io.StringIO()):
                rc = gs.main(["--repo-root", str(repo_root)])
        else:
            rc = gs.main(["--repo-root", str(repo_root)])
        if rc != 0:
            print("Error: generate_scorecard failed while rendering docs/SCORECARD.md", file=sys.stderr)
            return 1

    if args.json:
        print(json.dumps(entry, indent=2))
    else:
        print(f"Recorded audit_run:{entry['id']}")
    return 0


def _finish_mutation(args: argparse.Namespace, kind: str, mutator: Any) -> int:
    try:
        updated = _apply_toml_mutation(
            args.repo_root.resolve(),
            kind,
            mutator,
            wave=args.wave,
            render=not args.no_render,
            quiet_render=bool(args.json),
        )
    except (KeyError, ValueError, RuntimeError) as exc:
        print(f"Error: {exc}", file=sys.stderr)
        return 1

    if args.json:
        print(json.dumps(updated, indent=2))
    else:
        print(f"Updated {kind}:{updated['id']}")
    return 0


def build_parser() -> argparse.ArgumentParser:
    common = argparse.ArgumentParser(add_help=False)
    common.add_argument(
        "--repo-root",
        type=pathlib.Path,
        default=pathlib.Path(__file__).resolve().parents[1],
        help="Repository root directory.",
    )
    common.add_argument("--json", action="store_true", help="Emit structured JSON output.")

    mut_common = argparse.ArgumentParser(add_help=False, parents=[common])
    mut_common.add_argument("--wave", help="Optional audit_wave metadata string override.")
    mut_common.add_argument(
        "--no-render",
        action="store_true",
        help="Update catalog + SQLite DB without regenerating docs/SCORECARD.md.",
    )

    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="subcommand", required=True)

    sub.add_parser("sync", parents=[common], help="Rebuild scorecard/scorecard.db from scorecard/* catalogs.").set_defaults(func=_cmd_sync)
    sub.add_parser("check", parents=[common], help="Verify scorecard/scorecard.db matches scorecard/* catalogs.").set_defaults(func=_cmd_check)
    sub.add_parser("summary", parents=[common], help="Print compact summary metrics and per-area health.").set_defaults(func=_cmd_summary)

    p_brief = sub.add_parser("brief", aliases=["context"], parents=[common], help="Single-shot LLM session bootstrap summary.")
    p_brief.add_argument("--area", choices=sorted(gs.AREA_LABELS))
    p_brief.add_argument("--milestone")
    p_brief.set_defaults(func=_cmd_brief)

    p_next = sub.add_parser("next", parents=[common], help="List top unblocked open items ranked by priority and severity.")
    p_next.add_argument("--limit", type=int, default=10)
    p_next.add_argument("--area", choices=sorted(gs.AREA_LABELS))
    p_next.add_argument("--kind", choices=("bug", "perf", "debt", "roadmap"))
    p_next.set_defaults(func=_cmd_next)

    p_triage = sub.add_parser("triage", parents=[common], help="List open bugs needing triage and highlight missing fields.")
    p_triage.add_argument("--state", choices=("new", "needs_info"))
    p_triage.add_argument("--area", choices=sorted(gs.AREA_LABELS))
    p_triage.set_defaults(func=_cmd_triage)

    p_roadmap = sub.add_parser("roadmap", parents=[common], help="List planned and active feature roadmap items.")
    p_roadmap.add_argument("--status", choices=sorted(gs.ROADMAP_STATUS_VALUES))
    p_roadmap.add_argument("--area", choices=sorted(gs.AREA_LABELS))
    p_roadmap.add_argument("--milestone")
    p_roadmap.add_argument("--blocked", action="store_true")
    p_roadmap.add_argument("--include-closed", action="store_true")
    p_roadmap.set_defaults(func=_cmd_roadmap)

    p_debt = sub.add_parser("debt", parents=[common], help="List technical debt backlog items.")
    p_debt.add_argument("--kind", choices=sorted(gs.TECH_DEBT_KIND_VALUES))
    p_debt.add_argument("--area", choices=sorted(gs.AREA_LABELS))
    p_debt.add_argument("--include-closed", action="store_true")
    p_debt.set_defaults(func=_cmd_debt)

    p_history = sub.add_parser("history", parents=[common], help="Show recent audit and verification runs.")
    p_history.add_argument("--limit", type=int, default=10)
    p_history.add_argument("--milestone")
    p_history.set_defaults(func=_cmd_history)

    p_search = sub.add_parser("search", parents=[common], help="Full-text search across all scorecard tables.")
    p_search.add_argument("text")
    p_search.add_argument("--kind")
    p_search.add_argument("--area", choices=sorted(gs.AREA_LABELS))
    p_search.add_argument("--limit", type=int, default=20)
    p_search.set_defaults(func=_cmd_search)

    p_open = sub.add_parser("open", parents=[common], help="List non-fixed bug and performance findings.")
    p_open.add_argument("--area", choices=sorted(gs.AREA_LABELS))
    p_open.add_argument("--severity", choices=sorted(gs.SEVERITY_VALUES))
    p_open.add_argument(
        "--include-deferred",
        action=argparse.BooleanOptionalAction,
        default=True,
        help="Include items marked status='deferred' (default: true).",
    )
    p_open.set_defaults(func=_cmd_open)

    p_gaps = sub.add_parser("gaps", parents=[common], help="List features with missing or partial coverage.")
    p_gaps.add_argument(
        "--dim",
        choices=("gui", "cli", "mcp", "docs", "unit_tests", "playwright", "smoke", "audit_status"),
        help="Filter gaps to a specific dimension (or omit for any partial/no/non-verified).",
    )
    p_gaps.add_argument("--area", choices=sorted(gs.AREA_LABELS))
    p_gaps.set_defaults(func=_cmd_gaps)

    p_show = sub.add_parser("show", parents=[common], help="Show full details and linked records for a single item ID.")
    p_show.add_argument("item_id")
    p_show.set_defaults(func=_cmd_show)

    p_query = sub.add_parser("query", parents=[common], help="Run a read-only SQL query against scorecard.db.")
    p_query.add_argument("sql")
    p_query.set_defaults(func=_cmd_query)

    p_impact = sub.add_parser(
        "impact",
        parents=[common],
        help="Map modified files to impacted scorecard features (especially verified ones) and list/run checks.",
    )
    p_impact.add_argument("--files", nargs="*", help="Explicit repo-relative paths instead of reading git status.")
    p_impact.add_argument("--since", help="Also include committed changes since this git ref (e.g. origin/dev).")
    p_impact.add_argument("--staged", action="store_true", help="Analyze staged git diff instead of working tree.")
    p_impact.add_argument("--run", action="store_true", help="Execute impacted Cargo & Vitest verification suites.")
    p_impact.add_argument("--playwright", action="store_true", help="With --run, also execute impacted Playwright browser specs.")
    p_impact.add_argument("--strict-verified", action="store_true", help="Fail if impacted verified features lack mapped test commands.")
    p_impact.set_defaults(func=_cmd_impact)

    p_ubug = sub.add_parser("update-bug", parents=[mut_common], help="Update a bug item in scorecard/bugs.toml.")
    p_ubug.add_argument("id")
    p_ubug.add_argument("--status", choices=sorted(gs.WORK_STATUS_VALUES))
    p_ubug.add_argument("--severity", choices=sorted(gs.SEVERITY_VALUES))
    p_ubug.add_argument("--category", choices=sorted(gs.BUG_CATEGORY_VALUES))
    p_ubug.add_argument("--area", choices=sorted(gs.AREA_LABELS))
    p_ubug.add_argument("--target")
    p_ubug.add_argument("--summary")
    p_ubug.add_argument("--resolution")
    p_ubug.add_argument("--priority", choices=sorted(gs.PRIORITY_VALUES))
    p_ubug.add_argument("--triage-state", choices=sorted(gs.TRIAGE_STATE_VALUES))
    p_ubug.add_argument("--feature-id")
    p_ubug.add_argument("--affected-file", action="append")
    p_ubug.add_argument("--repro-steps")
    p_ubug.add_argument("--root-cause")
    p_ubug.add_argument("--regression-test")
    p_ubug.add_argument("--fixed-commit")
    p_ubug.set_defaults(func=_cmd_update_bug)

    p_uperf = sub.add_parser("update-perf", parents=[mut_common], help="Update a performance item in scorecard/performance.toml.")
    p_uperf.add_argument("id")
    p_uperf.add_argument("--status", choices=sorted(gs.WORK_STATUS_VALUES))
    p_uperf.add_argument("--severity", choices=sorted(gs.SEVERITY_VALUES))
    p_uperf.add_argument("--area", choices=sorted(gs.AREA_LABELS))
    p_uperf.add_argument("--target")
    p_uperf.add_argument("--summary")
    p_uperf.add_argument("--impact")
    p_uperf.add_argument("--fix-plan")
    p_uperf.add_argument("--verification")
    p_uperf.add_argument("--priority", choices=sorted(gs.PRIORITY_VALUES))
    p_uperf.add_argument("--feature-id")
    p_uperf.add_argument("--baseline-metric")
    p_uperf.add_argument("--target-metric")
    p_uperf.add_argument("--achieved-metric")
    p_uperf.add_argument("--fixed-commit")
    p_uperf.set_defaults(func=_cmd_update_perf)

    p_ufeat = sub.add_parser("update-feature", parents=[mut_common], help="Update a feature item in scorecard/features.toml.")
    p_ufeat.add_argument("id")
    p_ufeat.add_argument("--feature")
    p_ufeat.add_argument("--gui", choices=sorted(gs.COVERAGE_VALUES))
    p_ufeat.add_argument("--cli", choices=sorted(gs.COVERAGE_VALUES))
    p_ufeat.add_argument("--mcp", choices=sorted(gs.COVERAGE_VALUES))
    p_ufeat.add_argument("--docs", choices=sorted(gs.COVERAGE_VALUES))
    p_ufeat.add_argument("--unit-tests", choices=sorted(gs.COVERAGE_VALUES))
    p_ufeat.add_argument("--playwright", choices=sorted(gs.COVERAGE_VALUES))
    p_ufeat.add_argument("--smoke", choices=sorted(gs.COVERAGE_VALUES))
    p_ufeat.add_argument("--audit-status", choices=sorted(gs.AUDIT_STATUS_VALUES))
    p_ufeat.add_argument("--last-audited")
    p_ufeat.add_argument("--notes")
    p_ufeat.set_defaults(func=_cmd_update_feature)

    p_urel = sub.add_parser("update-reliability", parents=[mut_common], help="Update a reliability control in scorecard/reliability.toml.")
    p_urel.add_argument("id")
    p_urel.add_argument("--area", choices=sorted(gs.AREA_LABELS))
    p_urel.add_argument("--control")
    p_urel.add_argument("--status", choices=sorted(gs.RELIABILITY_STATUS_VALUES))
    p_urel.add_argument("--target")
    p_urel.add_argument("--evidence")
    p_urel.add_argument("--notes")
    p_urel.set_defaults(func=_cmd_update_reliability)

    p_add_bug = sub.add_parser("add-bug", parents=[mut_common], help="Add a new bug finding to scorecard/bugs.toml.")
    p_add_bug.add_argument("--id", help="Bug ID (auto-assigned AUDIT-NNN if omitted).")
    p_add_bug.add_argument("--audit-ref", default="", help="Optional audit reference (unique if non-empty).")
    p_add_bug.add_argument("--area", required=True, choices=sorted(gs.AREA_LABELS))
    p_add_bug.add_argument("--severity", required=True, choices=sorted(gs.SEVERITY_VALUES))
    p_add_bug.add_argument("--category", required=True, choices=sorted(gs.BUG_CATEGORY_VALUES))
    p_add_bug.add_argument("--status", default="open", choices=sorted(gs.WORK_STATUS_VALUES))
    p_add_bug.add_argument("--target", required=True)
    p_add_bug.add_argument("--summary", required=True)
    p_add_bug.add_argument("--resolution", default="")
    p_add_bug.add_argument("--priority", default="P2", choices=sorted(gs.PRIORITY_VALUES))
    p_add_bug.add_argument("--triage-state", choices=sorted(gs.TRIAGE_STATE_VALUES))
    p_add_bug.add_argument("--feature-id", default="")
    p_add_bug.add_argument("--affected-file", action="append")
    p_add_bug.add_argument("--repro-steps", default="")
    p_add_bug.add_argument("--root-cause", default="")
    p_add_bug.add_argument("--regression-test", default="")
    p_add_bug.add_argument("--fixed-commit", default="")
    p_add_bug.add_argument("--source", default="audit")
    p_add_bug.set_defaults(func=_cmd_add_bug)

    p_add_perf = sub.add_parser("add-perf", parents=[mut_common], help="Add a new performance item to scorecard/performance.toml.")
    p_add_perf.add_argument("--id", help="Perf ID (auto-assigned PERF-NNN if omitted).")
    p_add_perf.add_argument("--audit-ref", default="")
    p_add_perf.add_argument("--area", required=True, choices=sorted(gs.AREA_LABELS))
    p_add_perf.add_argument("--severity", required=True, choices=sorted(gs.SEVERITY_VALUES))
    p_add_perf.add_argument("--status", default="open", choices=sorted(gs.WORK_STATUS_VALUES))
    p_add_perf.add_argument("--target", required=True)
    p_add_perf.add_argument("--summary", required=True)
    p_add_perf.add_argument("--impact", required=True)
    p_add_perf.add_argument("--fix-plan", required=True)
    p_add_perf.add_argument("--verification", default="Pending")
    p_add_perf.add_argument("--priority", default="P2", choices=sorted(gs.PRIORITY_VALUES))
    p_add_perf.add_argument("--feature-id", default="")
    p_add_perf.add_argument("--baseline-metric", default="")
    p_add_perf.add_argument("--target-metric", default="")
    p_add_perf.add_argument("--achieved-metric", default="")
    p_add_perf.add_argument("--fixed-commit", default="")
    p_add_perf.set_defaults(func=_cmd_add_perf)

    p_add_rm = sub.add_parser("add-roadmap", parents=[mut_common], help="Add a roadmap feature to scorecard/roadmap.toml.")
    p_add_rm.add_argument("--id", help="Roadmap ID (auto-assigned RM-NNN if omitted).")
    p_add_rm.add_argument("--area", required=True, choices=sorted(gs.AREA_LABELS))
    p_add_rm.add_argument("--title", required=True)
    p_add_rm.add_argument("--status", default="planned", choices=sorted(gs.ROADMAP_STATUS_VALUES))
    p_add_rm.add_argument("--priority", default="P2", choices=sorted(gs.PRIORITY_VALUES))
    p_add_rm.add_argument("--effort", default="M", choices=sorted(gs.EFFORT_VALUES))
    p_add_rm.add_argument("--milestone-id", default="")
    p_add_rm.add_argument("--depends-on", action="append")
    p_add_rm.add_argument("--design-notes", default="")
    p_add_rm.add_argument("--acceptance", default="")
    p_add_rm.set_defaults(func=_cmd_add_roadmap)

    p_urm = sub.add_parser("update-roadmap", parents=[mut_common], help="Update a roadmap item in scorecard/roadmap.toml.")
    p_urm.add_argument("id")
    p_urm.add_argument("--area", choices=sorted(gs.AREA_LABELS))
    p_urm.add_argument("--title")
    p_urm.add_argument("--status", choices=sorted(gs.ROADMAP_STATUS_VALUES))
    p_urm.add_argument("--priority", choices=sorted(gs.PRIORITY_VALUES))
    p_urm.add_argument("--effort", choices=sorted(gs.EFFORT_VALUES))
    p_urm.add_argument("--milestone-id")
    p_urm.add_argument("--depends-on", action="append")
    p_urm.add_argument("--promoted-feature-id")
    p_urm.add_argument("--design-notes")
    p_urm.add_argument("--acceptance")
    p_urm.set_defaults(func=_cmd_update_roadmap)

    p_prm = sub.add_parser("promote-roadmap", parents=[mut_common], help="Mark a roadmap item shipped and link its features.toml ID.")
    p_prm.add_argument("id")
    p_prm.add_argument("--feature-id", required=True)
    p_prm.set_defaults(func=_cmd_promote_roadmap)

    p_add_debt = sub.add_parser("add-debt", parents=[mut_common], help="Add a technical debt item to scorecard/tech_debt.toml.")
    p_add_debt.add_argument("--id", help="Debt ID (auto-assigned DEBT-NNN if omitted).")
    p_add_debt.add_argument("--area", required=True, choices=sorted(gs.AREA_LABELS))
    p_add_debt.add_argument("--kind", required=True, choices=sorted(gs.TECH_DEBT_KIND_VALUES))
    p_add_debt.add_argument("--severity", default="medium", choices=sorted(gs.SEVERITY_VALUES))
    p_add_debt.add_argument("--priority", default="P2", choices=sorted(gs.PRIORITY_VALUES))
    p_add_debt.add_argument("--effort", default="M", choices=sorted(gs.EFFORT_VALUES))
    p_add_debt.add_argument("--status", default="open", choices=sorted(gs.TECH_DEBT_STATUS_VALUES))
    p_add_debt.add_argument("--feature-id", default="")
    p_add_debt.add_argument("--target", required=True)
    p_add_debt.add_argument("--summary", required=True)
    p_add_debt.add_argument("--rationale", default="")
    p_add_debt.add_argument("--fix-plan", default="")
    p_add_debt.add_argument("--verification", default="")
    p_add_debt.add_argument("--fixed-commit", default="")
    p_add_debt.set_defaults(func=_cmd_add_debt)

    p_udebt = sub.add_parser("update-debt", parents=[mut_common], help="Update a technical debt item in scorecard/tech_debt.toml.")
    p_udebt.add_argument("id")
    p_udebt.add_argument("--area", choices=sorted(gs.AREA_LABELS))
    p_udebt.add_argument("--kind", choices=sorted(gs.TECH_DEBT_KIND_VALUES))
    p_udebt.add_argument("--severity", choices=sorted(gs.SEVERITY_VALUES))
    p_udebt.add_argument("--priority", choices=sorted(gs.PRIORITY_VALUES))
    p_udebt.add_argument("--effort", choices=sorted(gs.EFFORT_VALUES))
    p_udebt.add_argument("--status", choices=sorted(gs.TECH_DEBT_STATUS_VALUES))
    p_udebt.add_argument("--feature-id")
    p_udebt.add_argument("--target")
    p_udebt.add_argument("--summary")
    p_udebt.add_argument("--rationale")
    p_udebt.add_argument("--fix-plan")
    p_udebt.add_argument("--verification")
    p_udebt.add_argument("--fixed-commit")
    p_udebt.set_defaults(func=_cmd_update_debt)

    p_add_ms = sub.add_parser("add-milestone", parents=[mut_common], help="Add a milestone to scorecard/milestones.toml.")
    p_add_ms.add_argument("--id", required=True)
    p_add_ms.add_argument("--title", required=True)
    p_add_ms.add_argument("--kind", default="audit_wave", choices=sorted(gs.MILESTONE_KIND_VALUES))
    p_add_ms.add_argument("--status", default="active", choices=sorted(gs.MILESTONE_STATUS_VALUES))
    p_add_ms.add_argument("--target-release", default="")
    p_add_ms.add_argument("--started-at", default="")
    p_add_ms.add_argument("--completed-at", default="")
    p_add_ms.add_argument("--exit-criteria", default="")
    p_add_ms.add_argument("--summary", default="")
    p_add_ms.set_defaults(func=_cmd_add_milestone)

    p_ums = sub.add_parser("update-milestone", parents=[mut_common], help="Update a milestone in scorecard/milestones.toml.")
    p_ums.add_argument("id")
    p_ums.add_argument("--title")
    p_ums.add_argument("--kind", choices=sorted(gs.MILESTONE_KIND_VALUES))
    p_ums.add_argument("--status", choices=sorted(gs.MILESTONE_STATUS_VALUES))
    p_ums.add_argument("--target-release")
    p_ums.add_argument("--started-at")
    p_ums.add_argument("--completed-at")
    p_ums.add_argument("--exit-criteria")
    p_ums.add_argument("--summary")
    p_ums.set_defaults(func=_cmd_update_milestone)

    p_add_audit = sub.add_parser("add-audit", parents=[mut_common], help="Append an audit/verification run to scorecard/audit_log.jsonl.")
    p_add_audit.add_argument("--id")
    p_add_audit.add_argument("--milestone-id", default="")
    p_add_audit.add_argument("--actor", default="agent")
    p_add_audit.add_argument("--git-sha", default="")
    p_add_audit.add_argument("--scope", required=True)
    p_add_audit.add_argument("--outcome", default="pass", choices=sorted(gs.AUDIT_OUTCOME_VALUES))
    p_add_audit.add_argument("--gate", action="append")
    p_add_audit.add_argument("--capture-metrics", action="store_true")
    p_add_audit.add_argument("--summary", required=True)
    p_add_audit.set_defaults(func=_cmd_add_audit)

    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    return int(args.func(args))


if __name__ == "__main__":
    raise SystemExit(main())

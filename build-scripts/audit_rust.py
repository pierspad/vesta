"""Fail on vulnerabilities or new RustSec warnings. Keep known warnings visible."""
import json
import subprocess
import sys

# See docs/RELEASE_READINESS.md for dependency paths and removal criteria.
REVIEWED = {
    ("unmaintained", "chrono", "RUSTSEC-2026-0543"),
    ("unmaintained", "proc-macro-error", "RUSTSEC-2024-0370"),
    ("unmaintained", "zbus_names", "RUSTSEC-2026-0371"),
    ("unmaintained", "zvariant", "RUSTSEC-2026-0370"),
    ("unmaintained", "zvariant_derive", "RUSTSEC-2026-0372"),
    ("unsound", "glib", "RUSTSEC-2024-0429"),
}


def check(report):
    failures = report["vulnerabilities"]["count"]
    for entry in report["vulnerabilities"]["list"]:
        print(entry["advisory"]["id"], entry["advisory"]["title"])
    for kind, entries in report["warnings"].items():
        for entry in entries:
            package = entry["package"]
            advisory = entry.get("advisory") or {}
            key = kind, package["name"], advisory.get("id")
            print(*key, package["version"], advisory.get("title", ""))
            failures += key not in REVIEWED
    return bool(failures)


if __name__ == "__main__":
    result = subprocess.run(["cargo", "audit", "--json"], stdout=subprocess.PIPE)
    sys.exit(check(json.loads(result.stdout)) or result.returncode)

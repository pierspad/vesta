"""Write a CycloneDX source inventory of the Cargo workspace and desktop npm lock."""
import base64
import json
from pathlib import Path
import subprocess
import sys
import tomllib
from urllib.parse import quote


def inventory():
    packages = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--locked", "--format-version", "1"]
    ))["packages"]
    lock = tomllib.loads(Path("Cargo.lock").read_text())["package"]
    hashes = {(p["name"], p["version"], p.get("source")): p.get("checksum") for p in lock}
    components = {}

    def add(kind, name, version, license_text, algorithm=None, digest=None):
        ref = f"pkg:{kind}/{quote(name)}@{quote(version)}"
        if not license_text:
            raise ValueError(f"Missing license for {ref}")
        item = {"type": "library", "name": name, "version": version,
                "purl": ref, "bom-ref": ref,
                "licenses": [{"license": {"name": license_text}}]}
        if digest:
            item["hashes"] = [{"alg": algorithm, "content": digest}]
        if components.setdefault(ref, item) != item:
            raise ValueError(f"Conflicting package metadata for {ref}")

    for p in packages:
        name, version = p["name"], p["version"]
        if name == "vesta" and not p["source"]:
            product = {"type": "application", "name": name, "version": version}
            continue
        checksum = hashes[name, version, p["source"]]
        add("cargo", name, version, p["license"], "SHA-256", checksum)

    npm = json.loads(Path("apps/vesta-gui/package-lock.json").read_text())["packages"]
    for path, p in npm.items():
        if not path or p.get("link"):
            continue  # Local targets have their own vendor/ entry.
        name = p.get("name") or path.split("node_modules/")[-1].removeprefix("vendor/")
        algorithm, _, encoded = p.get("integrity", "").partition("-")
        add("npm", name, p["version"], p["license"], algorithm.replace("sha", "SHA-"),
            base64.b64decode(encoded, validate=True).hex())
    if not any(key.startswith("pkg:npm/") for key in components):
        raise ValueError("Empty desktop package graph")
    return {"bomFormat": "CycloneDX", "specVersion": "1.6", "version": 1,
            "metadata": {"component": product},
            "components": [components[key] for key in sorted(components)]}


if __name__ == "__main__":
    report = inventory()
    output = Path(sys.argv[1])
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_text(json.dumps(report, indent=2, sort_keys=True) + "\n")
    print(f"Wrote {len(report['components'])} components to {output}")

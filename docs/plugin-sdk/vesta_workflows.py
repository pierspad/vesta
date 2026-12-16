"""Local provider catalog and sequential pipeline host for trusted Vesta plugins."""
import argparse
import asyncio
import json
import os
from pathlib import Path
import sys
import tempfile

from vesta_plugin import EXTENSION_KINDS, PROVIDER_KINDS, SCOPES, validate_manifest

LIMIT = 4 * 1024 * 1024
MAX_STEPS = 16


def schemas():
    ident = {"type": "string", "pattern": "^[a-zA-Z0-9_-]{1,64}$"}
    text = {"type": "string", "minLength": 1}
    command = {"type": "array", "minItems": 1, "items": {"type": "string"}}
    provider = {"enum": list(PROVIDER_KINDS)}
    scopes = {"type": "array", "items": {"enum": list(SCOPES)}}
    step = {"type": "object", "required": ["plugin", "kind"], "additionalProperties": False,
            "properties": {"plugin": ident, "kind": provider, "options": {"type": "object"}}}
    extension = {"type": "object", "required": ["id", "type", "label"],
                 "properties": {"id": ident, "type": {"enum": list(EXTENSION_KINDS)}, "label": text}}
    manifest = {"type": "object", "required": ["id", "name", "version", "apiVersion", "entry"],
                "properties": {"id": ident, "name": text, "version": text, "apiVersion": {"const": 1},
                               "entry": {"type": "object", "required": ["command"],
                                         "properties": {"command": command, "os": {
                                             "type": "object", "additionalProperties": command}}},
                               "permissions": {"oneOf": [scopes, {"type": "object",
                                                "properties": {"scopes": scopes}}]},
                               "extensions": {"type": "array", "items": extension},
                               "providers": {"type": "array", "uniqueItems": True, "items": provider}}}
    workflow = {"type": "object", "required": ["version", "steps"], "additionalProperties": False,
                "properties": {"version": {"const": 1}, "steps": {"type": "array", "minItems": 1,
                               "maxItems": MAX_STEPS, "items": step}}}
    return {"manifest": manifest, "workflow": workflow}


def catalog(directories):
    result = {}
    for directory in directories:
        root = directory.resolve(strict=True)
        errors = validate_manifest(str(root))
        if errors:
            raise ValueError("; ".join(errors))
        manifest = json.loads((root / "vesta-plugin.json").read_text(encoding="utf-8"))
        key = manifest["id"]
        if key in result:
            raise ValueError(f"Duplicate plugin id: {key}")
        result[key] = (root, manifest)
    return result


def plan(recipe, plugins):
    if (not isinstance(recipe, dict) or set(recipe) != {"version", "steps"}
            or type(recipe["version"]) is not int or recipe["version"] != 1
            or not isinstance(recipe["steps"], list) or not 1 <= len(recipe["steps"]) <= MAX_STEPS):
        raise ValueError("Expected a v1 workflow with 1 to 16 steps")
    jobs = []
    for step in recipe["steps"]:
        if (not isinstance(step, dict) or set(step) - {"plugin", "kind", "options"}
                or not isinstance(step.get("plugin"), str) or step["plugin"] not in plugins
                or not isinstance(step.get("options", {}), dict)):
            raise ValueError("Invalid step or plugin not explicitly supplied")
        root, manifest = plugins[step["plugin"]]
        kind = step.get("kind")
        if kind not in manifest.get("providers", []) or (jobs and kind != "translate"):
            raise ValueError("Unsupported provider or incompatible pipeline input")
        jobs.append((root, manifest, kind, step.get("options", {})))
    return jobs


async def invoke(job, value):
    root, manifest, kind, options = job
    platform = {"win32": "windows", "darwin": "macos"}.get(sys.platform, "linux")
    entry = manifest["entry"]
    cmd = entry.get("os", {}).get(platform, entry["command"])
    env = {k: os.environ[k] for k in ("PATH", "SystemRoot", "WINDIR", "LANG", "TEMP", "TMP", "TMPDIR")
           if k in os.environ}
    with tempfile.TemporaryDirectory() as data:
        env.update(VESTA_DATA_DIR=data, VESTA_PLUGIN_ID=manifest["id"], PYTHONIOENCODING="utf-8")
        proc = await asyncio.create_subprocess_exec(*cmd, cwd=root, env=env, stdin=asyncio.subprocess.PIPE,
                                                     stdout=asyncio.subprocess.PIPE, limit=LIMIT)
        try:
            for index, (method, params) in enumerate([
                ("initialize", {"dataDir": data, "locale": "en", "permissions": {"scopes": []}}),
                ("provider.run", {"kind": kind, "input": value, "options": options}),
                ("shutdown", {}),
            ], 1):
                line = json.dumps({"jsonrpc": "2.0", "id": index, "method": method,
                                   "params": params}, ensure_ascii=False).encode() + b"\n"
                if len(line) > LIMIT:
                    raise ValueError("Provider request exceeds 4 MiB")
                proc.stdin.write(line)
                await proc.stdin.drain()
                while True:
                    line = await proc.stdout.readline()
                    if not line or len(line) > LIMIT:
                        raise ValueError("Missing or oversized plugin response")
                    msg = json.loads(line)
                    if not isinstance(msg, dict) or msg.get("jsonrpc") != "2.0":
                        raise ValueError("Invalid plugin protocol")
                    if "id" not in msg and "method" in msg:
                        continue
                    if msg.get("id") != index or "error" in msg or "result" not in msg:
                        raise ValueError(f"{manifest['id']} failed during {method}")
                    break
                if method == "provider.run":
                    result = msg["result"]
                    if not isinstance(result, dict) or not isinstance(result.get("text"), str):
                        raise ValueError("Provider must return text")
                    value = result["text"]
            return value
        finally:
            if proc.returncode is None:
                try:
                    proc.kill()
                except ProcessLookupError:
                    pass
            # A paused StreamReader can otherwise keep wait() pending after kill.
            async def reap():
                while await proc.stdout.read(65536):
                    pass
                await proc.wait()
            try:
                await asyncio.wait_for(reap(), 2)
            except asyncio.TimeoutError:
                # A descendant may still hold the pipe open.
                if proc.returncode is None:
                    raise


async def run(jobs, source, timeout):
    if jobs[0][2] == "translate":
        with source.open("rb") as stream:
            raw = stream.read(LIMIT + 1)
        if len(raw) > LIMIT:
            raise ValueError("Text input exceeds 4 MiB")
        value = raw.decode("utf-8")
    else:
        if not source.is_file():
            raise ValueError("Expected a media file")
        value = str(source.resolve(strict=True))
    for job in jobs:
        value = await asyncio.wait_for(invoke(job, value), timeout)
    return value


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="action", required=True)
    sub.add_parser("schema").add_argument("contract", choices=schemas())
    sub.add_parser("catalog").add_argument("directories", nargs="+", type=Path)
    execute = sub.add_parser("run", help="Execute explicitly trusted provider directories")
    execute.add_argument("recipe", type=Path)
    execute.add_argument("--plugin", type=Path, action="append", required=True)
    execute.add_argument("--input", type=Path, required=True)
    execute.add_argument("--timeout", type=int, default=120)
    args = parser.parse_args()
    try:
        if args.action == "schema":
            print(json.dumps(schemas()[args.contract], indent=2))
        elif args.action == "catalog":
            print(json.dumps([{key: manifest.get(key) for key in
                               ("id", "name", "version", "permissions", "providers", "extensions")}
                              for _, manifest in catalog(args.directories).values()], indent=2))
        else:
            if args.timeout <= 0:
                raise ValueError("Timeout must be positive")
            jobs = plan(json.loads(args.recipe.read_text(encoding="utf-8")), catalog(args.plugin))
            sys.stdout.buffer.write(asyncio.run(run(jobs, args.input, args.timeout)).encode("utf-8"))
    except asyncio.TimeoutError:
        parser.error("Provider timed out")
    except (OSError, ValueError, asyncio.IncompleteReadError) as exc:
        parser.error(str(exc))


if __name__ == "__main__":
    main()

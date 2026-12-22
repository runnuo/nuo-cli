"""Enforce nuo-cli boundaries using this workspace's own Cargo graph."""
import json
from pathlib import Path
import subprocess

ROOT = Path(__file__).resolve().parents[1]
ALLOWED = {
    "nuo-cli": ["nuo-host", "nuo-protocol", "nuo-ui-primitives", "nuo-view"],
    "nuo-ui-primitives": [],
    "nuo-view": ["nuo-protocol", "nuo-ui-primitives", "nuo-ui-view"],
}
SIBLINGS = {
    "nuo-host": "nuo-lib",
    "nuo-protocol": "nuo-lib",
    "nuo-ui-view": "nuo-lib",
}


def cargo(*args):
    return subprocess.check_output(["cargo", *args], cwd=ROOT, text=True)


packages = json.loads(cargo("metadata", "--locked", "--no-deps", "--format-version", "1"))["packages"]
names = {p["name"] for p in packages}
if names != ALLOWED.keys():
    raise SystemExit(f"unreviewed workspace membership change: {names ^ ALLOWED.keys()}")
for package in packages:
    name = package["name"]
    expected_root = ROOT if name == "nuo-cli" else ROOT / "crates" / name
    if Path(package["manifest_path"]).parent != expected_root:
        raise SystemExit(f"unexpected package location for {name}: {package['manifest_path']}")
    deps = package["dependencies"]
    if name in ["nuo-cli"] and not any(
        d["name"] == "nuo-protocol" and d["kind"] is None and "wire" in d["features"]
        for d in deps
    ):
        raise SystemExit(f"{name} must enable Wire directly")
    for dep in deps:
        target = dep["name"]
        if not target.startswith("nuo-"):
            continue
        if target not in ALLOWED[name]:
            raise SystemExit(f"forbidden dependency: {name} -> {target}")
        if target in names:
            if dep.get("path") != str(ROOT / "crates" / target):
                raise SystemExit(f"{name} must use the workspace source of {target}")
        else:
            expected_git = f"git+https://github.com/runnuo/{SIBLINGS[target]}.git"
            source = dep.get("source") or ""
            if not source.startswith(expected_git):
                raise SystemExit(f"{name} must resolve {target} from {expected_git}, got {source!r}")

tree = cargo("tree", "--locked", "-p", "nuo-cli", "-e", "normal", "--prefix", "none")
resolved = {line.split()[0] for line in tree.splitlines() if line.strip()}
forbidden = resolved.intersection(["nuo-agent", "nuo-context", "nuo-workspace", "nuo-model-wire", "nuo-model-routing", "nuo-authorization", "nuo-agent-tools", "nuo-skills", "nuo-tool-execution", "nuo-plugin-host", "nuo-wire-server", "nuo-sessions", "nuo-server", "nuo-persistence", "nuo-tool-sdk"])
if forbidden:
    raise SystemExit(f"forbidden runtime dependencies: {sorted(forbidden)}")
print(f"{len(names)} nuo-cli workspace packages passed dependency checks")

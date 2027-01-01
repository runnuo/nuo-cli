"""Check the local and release dependency graphs for nuo-cli."""
import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tomllib

NETUNE = "https://github.com/ming2k/netune.git"
LIB = "https://github.com/runnuo/nuo-lib.git"
HOST = "nuo-cli"


def require(condition, message):
    if not condition:
        raise ValueError(message)


def read(path):
    return tomllib.loads(path.read_text())


def git(*args):
    return subprocess.check_output(["git", *args], text=True).strip()


def pin(manifest):
    data = read(manifest)
    dep = data.get("workspace", data)["dependencies"]["netune"]
    require(dep.get("git") == NETUNE and re.fullmatch(r"v\d+\.\d+\.\d+", dep.get("tag", "")),
            f"{manifest}: expected a tagged Netune dependency")
    return dep["tag"]


def align_netune(root):
    # Cargo patches can change sources, but cannot retag the same Git source.
    path = root / "Cargo.toml"
    current = pin(path)
    desired = pin(root.parent / "nuo-lib/Cargo.toml")
    if current == desired:
        return
    text = path.read_text()
    pattern = rf'(?m)^(netune\s*=\s*\{{[^\n]*?tag\s*=\s*"){re.escape(current)}"'
    updated, count = re.subn(pattern, rf'\g<1>{desired}"', text)
    require(count == 1, "cannot identify the Netune pin in Cargo.toml")
    path.write_text(updated)
    print(f"local Cargo.toml: Netune {current} -> {desired}")


def verify(root, graph, local):
    require(Path(graph["workspace_root"]).resolve() == root, "wrong Cargo workspace")
    require(Path(graph["target_directory"]).resolve() == root / "target",
            "use an independent target directory in each checkout")
    template = read(root / ".cargo/local.toml.example")
    bases = {
        LIB: root.parent / "nuo-lib",
    }
    require(template["patch"].keys() == bases.keys(), "unexpected sibling patch sources")
    origins = {name: url for url, deps in template["patch"].items() for name in deps}
    for url, deps in template["patch"].items():
        for name, spec in deps.items():
            expected = bases[url] / "crates" / name
            require((root / spec["path"]).resolve() == expected.resolve(),
                    f"{name}: unexpected patch directory")
    members = set(graph["workspace_members"])
    seen, revisions = set(), {}
    tag = pin(root / "Cargo.toml")
    if local:
        require(tag == pin(bases[LIB] / "Cargo.toml"), "Netune pin drift, rerun setup")
    for package in graph["packages"]:
        name, source = package["name"], package["source"]
        path = Path(package["manifest_path"]).resolve()
        if package["id"] in members:
            require(path.is_relative_to(root), f"external workspace member: {name}")
            continue
        if name == "netune" or name.startswith("netune-"):
            url = NETUNE
        elif name.startswith("optics-"):
            raise ValueError(f"unexpected Optics package: {name}")
        elif name.startswith("nuo-"):
            require(name in origins, f"{name}: missing from the sibling template")
            url = origins[name]
        else:
            require(source or path.is_relative_to(root), f"unexpected path dependency: {path}")
            continue
        require(name not in seen, f"multiple copies of {name}")
        seen.add(name)
        if local and url != NETUNE:
            expected = bases[url] / "crates" / name / "Cargo.toml"
            require(source is None and path == expected.resolve(), f"{name}: expected {expected}")
            continue
        expected_tag = re.escape(tag) if url == NETUNE else r"v\d+\.\d+\.\d+"
        pattern = rf"git\+{re.escape(url)}\?tag={expected_tag}#[0-9a-f]{{40}}"
        require(re.fullmatch(pattern, source or ""), f"{name}: unexpected source {source or path}")
        require(revisions.setdefault(url, source) == source, f"mixed revisions for {url}")
    require("netune" in seen, "Netune missing")
    require(not (origins.keys() - seen), f"unused sibling patches: {sorted(origins.keys() - seen)}")
    print(f"{root.name}: {'local' if local else 'release'} graph OK, Netune {tag} "
          f"({revisions[NETUNE].split('#')[1][:12]})")


def install_hook(root):
    # Respect Git's normal hooks directory and an existing forwarding hooksPath.
    custom = subprocess.run(["git", "config", "--get", "core.hooksPath"],
                            capture_output=True, text=True).stdout.strip()
    location = "--absolute-git-dir" if custom else "--git-common-dir"
    hook = Path(git("rev-parse", "--path-format=absolute", location)) / "hooks/pre-commit"
    if custom and Path(custom).resolve() == root / ".githooks":
        return
    launcher = '#!/bin/sh\nexec "$(git rev-parse --show-toplevel)/.githooks/pre-commit" "$@"\n'
    if hook.exists() or hook.is_symlink():
        require(hook.is_file() and hook.read_text() == launcher and os.access(hook, os.X_OK),
                f"preserve existing {hook} and chain .githooks/pre-commit manually")
    else:
        hook.parent.mkdir(exist_ok=True)
        with hook.open("x") as output:
            output.write(launcher)
        hook.chmod(0o755)
    if custom:
        print(f"Preserved {custom}. Check that pre-commit forwards to {hook}.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=["setup", "doctor", "verify-graph"])
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[1]
    os.chdir(root)
    require(root == Path(git("rev-parse", "--show-toplevel")), "run at the repository root")
    require(read(root / "Cargo.toml")["package"]["name"] == HOST, "wrong application checkout")
    local = git("branch", "--show-current") == "local"
    if local:
        require(git("rev-parse", "--absolute-git-dir") !=
                git("rev-parse", "--path-format=absolute", "--git-common-dir"),
                "local requires a linked worktree")
    config = root / ".cargo/config.toml"
    template = root / ".cargo/local.toml.example"
    require(not config.with_suffix("").exists(), "remove ambiguous legacy .cargo/config")
    require(not config.is_symlink(), "use a worktree-specific .cargo/config.toml")
    require(not git("ls-files", ".cargo/config", ".cargo/config.toml"),
            "machine-specific Cargo config must stay untracked")
    setup = args.command == "setup"
    if local and setup and not config.exists():
        with config.open("x") as output:
            output.write(template.read_text())
    settings = read(config) if config.exists() else {}
    if local:
        expected = read(template)
        for key in ("patch", "env"):
            require(settings.get(key, {}) == expected.get(key, {}),
                    f"review {key} in {config} against {template}")
        if setup:
            align_netune(root)
    else:
        require("patch" not in settings, "sibling patches require the local branch")
    if setup and local:
        subprocess.run(["cargo", "metadata", "--format-version", "1"],
                       check=True, stdout=subprocess.DEVNULL)
    command = ["cargo", "metadata", "--locked", "--format-version", "1"]
    if args.command == "doctor":
        command.append("--offline")
    graph = json.loads(subprocess.check_output(command))
    verify(root, graph, local)
    if setup:
        install_hook(root)
    elif args.command == "doctor":
        hook = Path(git("rev-parse", "--git-path", "hooks/pre-commit"))
        require(os.access(hook, os.X_OK), "pre-commit hook missing, run setup")
        print(f"Git pre-commit entry: {hook}")


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, KeyError, subprocess.CalledProcessError) as error:
        sys.exit(f"worktree: {error}")

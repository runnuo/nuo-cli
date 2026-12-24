"""Run the shared worktree checks from this host checkout."""
from pathlib import Path
import os
import runpy

root = Path(__file__).resolve().parents[1]
tool = root.parent / "nuo-lib/scripts/worktree.py"
if not tool.is_file():
    raise SystemExit(f"Check out a matching nuo-lib next to this repository (missing {tool})")
os.chdir(root)
runpy.run_path(str(tool), run_name="__main__")

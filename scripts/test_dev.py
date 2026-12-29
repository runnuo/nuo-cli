"""Exercise the main branch guard with disposable Git worktrees."""
from pathlib import Path
import os
import shutil
import subprocess
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[1]


class Workspace(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory(prefix="workspace test ")
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        self.primary = self.root / "main" / "nuo-cli"
        self.local = self.root / "workspace" / "nuo-cli-local"
        self.local.parent.mkdir()
        self.env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
        self.env.update(GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1",
                        GIT_AUTHOR_NAME="Test", GIT_AUTHOR_EMAIL="test@example.org",
                        GIT_COMMITTER_NAME="Test", GIT_COMMITTER_EMAIL="test@example.org")

    def command(self, *args, ok=True):
        result = subprocess.run(args, cwd=self.root, env=self.env, text=True,
                                capture_output=True)
        self.assertEqual(result.returncode == 0, ok, result.stderr)
        return result

    def test_main_guard_and_deliberate_promotion(self):
        self.command("git", "init", "-b", "main", self.primary)
        git = ["git", "-C", self.primary]
        commit = ["commit", "--allow-empty", "-m", "test"]
        self.command(*git, *commit)
        self.command(*git, "worktree", "add", "-b", "local", self.local)
        shutil.copy2(ROOT / ".githooks/pre-commit", self.primary / ".git/hooks/pre-commit")
        self.command("git", "-C", self.local, *commit)
        result = self.command(*git, *commit, ok=False)
        self.assertIn("local worktree", result.stderr)
        self.command(*git, "-c", "nuo.promote=true", *commit)
        self.command(*git, "worktree", "remove", self.local)
        self.command(*git, *commit)


if __name__ == "__main__":
    unittest.main()

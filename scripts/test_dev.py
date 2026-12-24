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
        self.root = Path(temp.name)
        (self.root / "runnuo").mkdir()
        (self.root / "runnuo-release").mkdir()
        self.env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
        self.env.update(GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1",
                        GIT_AUTHOR_NAME="Test", GIT_AUTHOR_EMAIL="test@example.org",
                        GIT_COMMITTER_NAME="Test", GIT_COMMITTER_EMAIL="test@example.org")

    def command(self, *args, ok=True):
        result = subprocess.run(args, cwd=self.root, env=self.env, text=True,
                                capture_output=True)
        self.assertEqual(result.returncode == 0, ok, result.stderr)
        return result

    def pair(self, host):
        release = self.root / "runnuo-release" / host
        local = self.root / "runnuo" / host
        self.command("git", "init", "-b", "main", release)
        self.command("git", "-C", release, "commit", "--allow-empty", "-m", "base")
        self.command("git", "-C", release, "worktree", "add", "-b", "local", local)

    def test_main_guard_and_deliberate_promotion(self):
        host = "nuo-cli"
        hook = ROOT / ".githooks/pre-commit"
        self.pair(host)
        shutil.copy2(hook, self.root / "runnuo-release" / host / ".git/hooks/pre-commit")
        git = ["git", "-C", "runnuo-release/" + host]
        commit = ["commit", "--allow-empty", "-m", "test"]
        self.command("git", "-C", "runnuo/" + host, *commit)
        result = self.command(*git, *commit, ok=False)
        self.assertIn("local worktree", result.stderr)
        self.command(*git, "-c", "nuo.promote=true", *commit)
        self.command(*git, "worktree", "remove", self.root / "runnuo" / host)
        self.command(*git, *commit)


if __name__ == "__main__":
    unittest.main()

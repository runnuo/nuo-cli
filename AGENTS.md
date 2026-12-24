# Development checkout

Before editing, check `git status --short --branch` and `git worktree list`.
Use `runnuo/nuo-cli` on branch `local` for development, docs and tests.
The primary checkout at `runnuo-release/nuo-cli` on branch `main` is
reserved for explicitly requested integration, promotion and releases.
Both directories have the same basename. Confirm the branch after resuming.

Preserve pending work. Keep the local Cargo lock and Netune pin adjustments
unstaged. See the linked checkout instructions in README.md.

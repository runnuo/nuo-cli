# Development checkout

Check `git branch --show-current` and `git worktree list` before editing.
If a linked `local` branch exists, use it for development, including docs,
tests and formatting. Its usual path is `../nuo-cli-local` from the
primary checkout. Verify that the path belongs to this repository.
Use the workspace command `./dev cli` for a protected session.

Use `main` only for an explicitly requested release, promotion or sync.
Never discard existing changes to move work between checkouts. Keep the
local Cargo lock and local Netune pin adjustments unstaged.
See `nuo-lib/docs/dev/guides/worktrees.md` in the sibling library.

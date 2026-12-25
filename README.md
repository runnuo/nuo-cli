# nuo-cli

Standalone pure-protocol terminal client (CLI + interactive TUI) for [`runnuo/nuo-server`](https://github.com/runnuo/nuo-server).

`nuo-cli` has **zero backend runtime dependencies**: it links Wire contracts and host primitives from `nuo-lib`, and speaks the documented Wire Protocol over local IPC or WebSocket/HTTP. It never spawns or owns the server process.

[Local verification](docs/dev/guides/local-verification.md)

## Agents

Use `/agent` to list definitions, `/agent NAME` to switch in place, or
`/agent NAME --new` to start a fresh thread. The headless form is
`nuo thread open --agent NAME`. Thread filters also accept `--agent`.
Older scripts can keep using `/role` and `--role`.

## Server plugin actions

Use `nuo action list` to discover actions on the local daemon. Run
`nuo action PLAN ACTION [EVENT_ID] [--json]`. Only triggers take an event
ID. For a network connection use `nuo action --remote ADDR list` with
NUO_TOKEN set. The owner chooses which actions to share per schedule.
Local UI extensions remain separate.

## Project setup

Run `nuo init [DIR]` to create missing skills, instructions, an example skill,
`AGENTS.md` and a starter `.gitignore`. Existing files are preserved.
This command runs locally and does not require a daemon.

## Quick Start

1. Start [`nuo-server`](https://github.com/runnuo/nuo-server) (foreground, systemd user service, or socket unit).
2. Run the client:

```bash
cargo run --bin nuo
```

To build and install this checkout into `${PREFIX:-$HOME/.local}/bin/nuo`:

```bash
./scripts/dev/build-and-install.sh            # dev_fast profile: seconds per edit
./scripts/dev/build-and-install.sh --release  # shipping profile
./scripts/dev/build-and-install.sh --no-build # install already-built binary
./scripts/dev/uninstall.sh
```

Remote server:

```bash
# Supply NUO_TOKEN via your secret manager. Plaintext requires a loopback IP.
nuo --remote wss://nuo.example.com
```

The default build runs both `--headless` prompts and the TUI. A build with `--no-default-features` is for management commands only.

## CLI plugins

[Install a local CLI plugin](docs/reference/tui/plugins.md) for ASCII glyphs, landing art and navigation shortcuts. [console.json](examples/plugins/console.json) is a complete example. Server tools, roles and providers remain under `nuo-server plugin`.

## Workspace Layout

- `src/` — `nuo` binary (CLI commands, headless mode, interactive TUI shell)
- `crates/nuo-view` — pure, zero-IO domain presentation views
- `crates/nuo-ui-primitives` — domain-agnostic terminal UI primitives and themes

## Documentation

- [Getting Started](docs/tutorials/getting-started.md)
- [Build and Run](docs/how-to/build-and-run.md)
- [Command Reference](docs/reference/commands.md)
- [Terminal UI Reference](docs/reference/tui/index.md)
- [The Terminal UI](docs/explanation/tui.md)
- [Terminal Shortcuts & Conflicts](docs/explanation/terminal-shortcuts-and-conflicts.md)
- [Architectural Decision Records](docs/adr/README.md)

## Wire integration test

Run from this checkout with the daemon sources and their build dependencies alongside it. The server fixture starts a private daemon and runs this project's assertions.

```sh
cargo build --locked --bin nuo
(cd ../nuo-server && cargo build --locked --bin nuo-server)
python3 ../nuo-server/scripts/check_wire.py --peer python3 scripts/check_wire.py
```

## Linked development checkout

Develop in `runnuo/nuo-cli` on branch `local`. Keep `main` in
`runnuo-release/nuo-cli`. For the first setup, start in `runnuo-release/nuo-cli` with
the sibling dependencies checked out in `runnuo/`.

```sh
python3 scripts/dev.py setup
git worktree add -b local ../../runnuo/nuo-cli main
```

Skip creation for an existing linked checkout. In `runnuo/nuo-cli` run

```sh
git status --short --branch
python3 scripts/dev.py setup
python3 scripts/dev.py doctor
```

Keep the generated lockfile and any local Netune pin adjustment unstaged. Use `python3 scripts/dev.py verify-graph` to verify the locked dependency graph before promotion.

[Project governance](docs/governance.md)

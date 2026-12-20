# nuo-cli

Standalone pure-protocol terminal client (CLI + interactive TUI) for [`runnuo/nuo-server`](https://github.com/runnuo/nuo-server).

`nuo-cli` has **zero backend runtime dependencies**: it links Wire contracts and host primitives from `../nuo-lib`, and speaks the documented Wire Protocol over local IPC or WebSocket/HTTP. It never spawns or owns the server process.

[Testing and local verification](docs/dev/testing.md)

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

To build and install this checkout into `${PREFIX:-$HOME/.local}/bin/nuo` and run it:

```bash
./scripts/dev/build-install-run.sh
./scripts/dev/build-install-run.sh --no-build -- status --check --json
./scripts/dev/uninstall.sh
```

Remote server:

```bash
# Supply NUO_TOKEN via your secret manager. Plaintext requires a loopback IP.
nuo --remote wss://nuo.example.com
```

The default build runs both `--headless` prompts and the TUI. A build with `--no-default-features` is for management commands only.

## Workspace Layout

- `src/` — `nuo` binary (CLI commands, headless mode, interactive TUI shell)
- `crates/nuo-view` — pure, zero-IO domain presentation views
- `crates/nuo-ui-primitives` — domain-agnostic terminal UI primitives and themes

Shared crates are consumed from `../nuo-lib/crates/` (`nuo-protocol`, `nuo-host`); none are mirrored here.

## Documentation

- [Getting Started](docs/tutorials/getting-started.md)
- [Build and Run](docs/how-to/build-and-run.md)
- [Command Reference](docs/reference/commands.md)
- [Terminal UI Reference](docs/reference/tui/index.md)
- [The Terminal UI](docs/explanation/tui.md)
- [Terminal Shortcuts & Conflicts](docs/explanation/terminal-shortcuts-and-conflicts.md)
- [Local Development](docs/dev/local-dev.md)
- [Architectural Decision Records](docs/adr/README.md)

## Wire integration test

Run from this checkout with the daemon sources and their build dependencies alongside it. The server fixture starts a private daemon and runs this project's assertions.

```sh
cargo build --locked --bin nuo
(cd ../nuo-server && cargo build --locked --bin nuo-server)
python3 ../nuo-server/scripts/check_wire.py --peer python3 scripts/check_wire.py
```

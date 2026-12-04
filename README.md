# nuo-cli

Standalone terminal client (CLI + interactive TUI) for [`runnuo/nuo-server`](https://github.com/runnuo/nuo-server).

`nuo-cli` has **zero backend crate dependencies** (`nuo-server`, `nuo-engine`, `nuo-persistence`, providers, SQLite, WASM, and tree-sitter are completely absent). It communicates with `nuo-server` exclusively over the documented [Wire Protocol](https://github.com/runnuo/nuo-server/blob/main/docs/reference/wire-protocol.md) (local UDS/IPC or WebSocket/HTTP).

## Quick Start

1. Start [`nuo-server`](https://github.com/runnuo/nuo-server) (for example via `systemd --user start nuo-server` or `nuo-server` in a terminal).
2. Run the client:

```bash
cargo run --bin nuo
```

Or connect to a remote `nuo-server`:

```bash
nuo --remote http://host:9800 --token <token>
```

## Workspace Layout

- `crates/nuo-cli` — `nuo` binary (CLI subcommands, transport client, interactive TUI shell)
- `crates/nuo-view` — pure, zero-IO agent presentation views
- `crates/nuo-ui-primitives` — domain-agnostic terminal UI primitives and themes
- `crates/nuo-protocol` / `crates/nuo-tool` / `crates/nuo-host` — client-side wire framing, display vocabulary, and OS helpers

## Documentation

- **[Getting Started](docs/tutorials/getting-started.md)** — build `nuo-cli`, connect to `nuo-server`, and run your first turn.
- **[Build and Run](docs/how-to/build-and-run.md)** — installation, TUI basics, headless automation, and remote connections.
- **[Built-in Command Reference](docs/reference/commands.md)** — CLI subcommands, slash commands, effect classes, and exit codes.
- **[Terminal UI Reference](docs/reference/tui/index.md)** — visual language, design tokens, viewport layout, modals, trust gate, and interaction pipeline.
- **[The Terminal UI](docs/explanation/tui.md)** — rendering philosophy, retained canvas diffing, and zone design.
- **[Terminal Shortcuts & Conflicts](docs/explanation/terminal-shortcuts-and-conflicts.md)** — keybindings, POSIX line discipline collisions, and terminal emulator setup.
- **[RFC-0005: Contextual Command Palette](docs/rfc/0005-contextual-command-palette.md)** — command palette projection model.
- **[Local Development](docs/dev/local-dev.md)** — contributor workflow, dev sandbox, and `scene_gallery`.
- **[Architectural Decision Records](docs/adr/README.md)** — post-split architectural decisions starting from `ADR-0001`.

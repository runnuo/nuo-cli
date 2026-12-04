# Getting Started with Nuo CLI

In this tutorial you build `nuo-cli` from a clean clone, connect to a running [`nuo-server`](https://github.com/runnuo/nuo-server), and run your first interactive and headless turns.

---

## Prerequisites

- A running [`nuo-server`](https://github.com/runnuo/nuo-server) instance (local IPC or remote WebSocket/HTTP).
- Rust toolchain (pinned in `rust-toolchain.toml`).

---

## 1. Build the CLI

```bash
cargo build --release --bin nuo
```

`nuo-cli` is a pure-protocol client with zero backend dependencies. It communicates with `nuo-server` exclusively over the [Wire Protocol](https://github.com/runnuo/nuo-server/blob/main/docs/reference/wire-protocol.md).

---

## 2. Launch the Interactive Terminal UI

```bash
# Auto-discover and attach to the local nuo-server
./target/release/nuo

# Open the thread picker or attach directly by thread id
./target/release/nuo -t
./target/release/nuo -t <thread_id>

# Resume the most recent matching thread
./target/release/nuo --resume
```

Inside the TUI:
- Press `F1` (or `Alt-h`) for the contextual help card and keymap.
- Press `Alt-k` to open the command palette.
- Type `/models` to switch models, `/tools` or `/permissions` to inspect session controls.

---

## 3. Run a Headless Turn

```bash
./target/release/nuo --headless -p "Summarize the current workspace"
```

Or target a remote `nuo-server`:

```bash
./target/release/nuo --remote http://host:9800 --token "$NUO_TOKEN" --headless -p "Check status"
```

---

## Next Steps

- [Build and Run](../how-to/build-and-run.md): installation, headless pipelines, remote connections, and thread/server commands.
- [Built-in Command Reference](../reference/commands.md): complete CLI and slash command catalog.
- [Terminal UI Reference](../reference/tui/index.md): viewport layout, visual language, modals, and keyboard interactions.
- [The Terminal UI](../explanation/tui.md): rendering architecture and zero-jitter canvas diffing.

# How to Build and Run Nuo CLI

Build and install the standalone `nuo` binary, launch the interactive TUI, run headless one-shot turns, and connect to local or remote `nuo-server` instances.

---

## 1. Build and Install

```bash
cargo build --release --bin nuo
mkdir -p ~/.local/bin
install -m 755 target/release/nuo ~/.local/bin/nuo
```

Verify the binary:

```bash
nuo --version
nuo --help
```

---

## 2. Connect to `nuo-server`

### Local Discovery (Default)

When `nuo-server` is running locally (via `systemd --user`, a terminal, or dev sandbox), `nuo` discovers its Unix Domain Socket and bearer token automatically from the platform state directory (`$XDG_STATE_HOME/nuo/` or `NUO_HOME`).

### Remote Server

```bash
nuo --remote http://host:9800 --token "$NUO_TOKEN"
# or WebSocket URL:
nuo --remote wss://host:9800 --token "$NUO_TOKEN"
```

---

## 3. Interactive Terminal UI

```bash
nuo                    # Launch TUI
nuo -t                 # Thread picker
nuo -t <thread_id>     # Attach directly to a thread
nuo --resume           # Resume most recent matching thread
nuo --role operator    # Launch with a specific role plugin
```

Key interactions:
- `F1` / `Alt-h`: Contextual help card and reference tab.
- `Alt-k`: Contextual command palette (Connections, Usage, Quotas, Notices, Skills, MCP).
- `Alt-t`: Start a new thread tab; `Alt-0`: Dashboard; `Alt-,`: Settings.
- `Ctrl-c`: Interrupt active turn (twice to leave the terminal cleanly).

---

## 4. Headless Automation

```bash
# One-shot prompt
nuo --headless -p "Explain the workspace layout"

# Pipe stdin as context
git diff | nuo --headless -p "Review this diff"

# Structured JSON output
nuo --headless --json -p "List modified files"

# Non-interactive tool approval (use only in trusted workspaces)
nuo --headless --auto-approve -p "Run cargo test and summarize failures"
```

---

## 5. Inspect Status & Threads

```bash
nuo status [--watch|--json|--all|--diagnostic]
nuo thread ls [--role <id>] [--workspace <path>]
nuo thread open [id]
nuo thread stop <id>
nuo thread rm <id>
nuo completions <bash|zsh|fish>
```

For full command semantics, see [Built-in Command Reference](../reference/commands.md).

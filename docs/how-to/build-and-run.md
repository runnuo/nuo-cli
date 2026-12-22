# How to Build and Run Nuo CLI

Build and install the standalone `nuo` binary, launch the interactive TUI, run headless one-shot turns, and connect to local or remote `nuo-server` instances.

---

## 1. Build and Install

```bash
cargo build --release --bin nuo
# Or build and install into ${PREFIX:-$HOME/.local}/bin/nuo from this checkout
# (`--release` selects the shipping profile; the default `dev_fast` profile is
# optimized but incremental, so an edit rebuilds in seconds):
./scripts/dev/build-and-install.sh
```

Verify the binary:

```bash
nuo --version
nuo --help
```

---

## 2. Connect to `nuo-server`

### Local Discovery (Default)

When `nuo-server` is running locally (via `systemd --user` socket activation, a foreground process, or a dev sandbox), `nuo` discovers its endpoint and bearer token from the discovery record located by `nuo-server --print-discovery-path`. If no record exists, interactive/headless commands may make one connection to the supervisor-owned local socket to trigger activation; passive commands such as `nuo status` never do.

### Remote Server

Workspaces are co-located with `nuo-server`, so remote launches never send your local `cwd` to the remote host:

```bash
# Supply NUO_TOKEN from your secret manager.
# Bare launch opens the remote Dashboard to pick a thread or start a new one.
nuo --remote wss://nuo.example.com

# Target an explicit absolute workspace path on the remote server:
nuo --remote wss://nuo.example.com --project /srv/projects/my-app

# Attach directly to a remote thread:
nuo --remote wss://nuo.example.com -t <thread_id>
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

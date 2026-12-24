# Command Reference

`nuo` is a pure-protocol client. Server lifecycle belongs to `nuo-server`;
`nuo` discovers or wakes a supervisor-owned local listener, attaches over Wire,
and manages user threads. Manage server packages with `nuo-server plugin`. The TUI loads [local CLI plugins](tui/plugins.md) from its own configuration directory.

## Top-Level CLI

```text
nuo [OPTIONS] [PROMPT]             # interactive fresh thread (or positional prompt)
nuo [OPTIONS] <COMMAND>

Commands:
  thread [open|ls|stop|rm]         browse, resume, stop, or delete threads
  status [--watch|--json|--all|--diagnostic]
  status [--check|--info|--ping] [--remote ADDR] [--json]
  update [--check] [VERSION]       check or install a newer CLI image
  init [DIR]                       scaffold project instructions and .nuo/skills/
  completions <bash|zsh|fish>
  help [COMMAND]
```

Interactive-only entrypoints are also accepted (through the TUI parser):
`nuo attach [ID]`, `nuo dashboard`, and `nuo settings [CATEGORY]`.

### Project skills

`nuo init [DIR]` creates `.nuo/skills/example/SKILL.md` and preserves existing
files. Add each project skill under `.nuo/skills/<name>/SKILL.md`. This is
the only project directory scanned automatically.

For existing projects, move skill folders from `.agents/skills/` or `skills/`
into `.nuo/skills/`, resolving duplicate names before moving. Start a new
session and review the files before running `/trust skills`. Use `/skills` to
check the catalog.

### Common Options

- `-t, --thread [ID]` — attach to a thread (picker when ID omitted)
- `--headless` — run a prompt non-interactively and stream output
- `-p, --prompt <TEXT>` / `--print <TEXT>` — prompt for headless or initial TUI input
- `-i, --interactive` — force interactive TUI mode
- `-j, --json` — structured output where supported
- `-r, --role <ID>` — staff a new thread with `developer` or an installed role plugin
- `--resume` — resume the most recent matching thread
- `--auto-approve` / `--unattended` — auto-approve tool permissions
- `--no-confinement` — disable workspace filesystem confinement
- `--project <PATH>` — operate on a specific project root on the target server (local launches resolve relative paths against local `cwd` and default to `cwd`; remote launches require an absolute path on the remote server and never fall back to local `cwd`)
- `--remote <ADDR>` / `--token <TOKEN>` — connect to an explicit remote server (bare launch opens the remote Dashboard; pass `--project <REMOTE_PATH>`, `-t <ID>`, or `--new` to target a thread directly)
- `--new` / `-n` — open a blank thread instead of restoring the desk
- `-V, --version`, `-h, --help`

## Global TUI controls

The bottom row shows the current server connection. Use **Alt-k → Connections**
to add a preset with **a** or a custom endpoint with **c**. **F1** opens help.
**Alt-o** opens the notice log. These shortcuts follow the active keymap.

## Read-only diagnostics

Choose one probe for a single handshake without creating a thread or activating a stopped server.

```bash
nuo status --check --json
nuo status --ping
nuo status --info --remote wss://nuo.example.com
```

Use `NUO_TOKEN` for remote probes. The check fails for an unreachable, incompatible,
unready or storage-unhealthy instance. Inspect systemd with
`systemctl --user status nuo-server.socket nuo-server.service`.

## Thread Management

```bash
nuo thread open [ID] [--role ROLE]
nuo thread ls [--json] [--hosted] [--role ROLE] [--workspace PATH]
nuo thread stop ID [--force]
nuo thread stop --all [--force] [--role ROLE] [--workspace PATH]
nuo thread rm ID [--force]
nuo thread rm --all [--dry-run] [--force] [--role ROLE] [--workspace PATH]
```

`stop` ends a resident driver while keeping durable history; `rm` permanently
deletes history in the selected scope.

## Interactive Slash Commands

Slash commands are declared once in
`nuo-server/src/composition/startup.rs`; completion, help, and
dispatch are generated from that table. Common families include:

- model/provider: `/models`, `/provider`
- session: `/role`, `/compact`, `/clear`, `/title`, `/fork`, `/threads`
- context & tools: `/tools`, `/mcp`, `/skills`, `/context`, `/permissions`
- controls: `/auto-approve`, `/confinement`, `/language`, `/unattended`
- inspection: `/help`, `/status`, `/stats`, `/trace`, `/export`

Use `/help` or `F1` inside the TUI for the current command list and usage.

# Command Reference

`nuo` is a pure-protocol client. Server lifecycle belongs to `nuo-server`;
`nuo` discovers or wakes a supervisor-owned local listener, attaches over Wire,
and manages user threads. Manage server packages with `nuo-server plugin`. The TUI loads [local CLI plugins](tui/plugins.md) from its own configuration directory.

## Top-Level CLI

```text
nuo [OPTIONS] [PROMPT]             # interactive fresh thread (or positional prompt)
nuo [OPTIONS] <COMMAND>

Commands:
  action [--remote ADDR] list [--json]
  action --setup [DIGEST PLAN SESSION [--prompt TEXT] [--set KEY=VALUE]... [--apply REVIEW_ID]] [--json]
  action --manage PLAN [pause|edit|resume|archive] [--set KEY=VALUE]... [--apply REVIEW_ID] [--json]
  action --inspect PLAN [--json]
  action [--remote ADDR] PLAN ACTION [EVENT_ID] [--json]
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

### Workflow lifecycle

Use `nuo action --manage PLAN` locally for current settings, charges and
retained reports. Add `pause`, `edit`, `resume` or `archive` to preview that
operation. Repeat the same arguments with the returned `--apply REVIEW_ID`.
Edit only while paused. Supply repeated `--set KEY=VALUE` options, including
`plan.prompt` for the objective. Set `plan.every_secs` before the first run
with `plan.max_cost_nano_usd` to opt into periodic work. Resume may dispatch
immediately. Archive retains existing history and server-wide grants.

### Workflow diagnostics

Run `nuo action list` to find the schedule and its declared actions.
Run `nuo action --setup` locally to list installed workflow presets with
a trigger, including the declared keys and defaults. Use repeated
`--set KEY=VALUE` options to override them on both preview and apply.
For example, `--set ttl_secs=7200 --set plan.notify=high` changes Scout's
evidence lifetime and the server notification policy. Record indices start
at 1. Use `--json` to read `manifest.inputs` and `input_defaults`.

Supply a workflow digest, unused plan ID and saved thread ID
to preview a manual plan. Review server-wide grants and costs. Repeat the
same arguments with `--apply REVIEW_ID` to save. In JSON, a null `confirm`
on an unapplied preview means prerequisites need attention. The review
includes private plan inputs. Keep it local. Use a separate trigger action
to run the workflow.

Use `nuo action --inspect PLAN` on the owner's machine for timing,
usage and recent task results. With `--json` the result is one binding
with a `runtime` field. Read `runtime.readiness` for the parent status,
default route and actionable dependency findings. A saved parent needs
to be opened before the live tool check. Remote action sharing excludes
these diagnostics. The exit code indicates whether inspection succeeded.
Check the reported findings separately.

If the plan offers a run action, give each new request a unique event ID.
Reuse that ID when retrying delivery. A pending signal waits for eligibility.
Refreshing inspection is safe and does not start a task.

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

# Command Reference

`nuo` is a pure-protocol client. Server lifecycle belongs to `nuo-server`;
`nuo` discovers or wakes a supervisor-owned local listener, attaches over Wire,
and manages user threads. Use `nuo package` to review and install packages. Server plugin administration remains available through `nuo-server plugin`. The TUI loads [local CLI plugins](tui/plugins.md) from its own configuration directory.

## Top-Level CLI

```text
nuo [OPTIONS] [PROMPT]             # interactive fresh thread (or positional prompt)
nuo [OPTIONS] <COMMAND>

Commands:
  action [--remote ADDR] list [--json]
  action --setup [DIGEST PLAN SESSION [--prompt TEXT] [--set KEY=VALUE]... [--apply REVIEW_ID]] [--json]
  action --manage PLAN [pause|edit|resume|archive] [--set KEY=VALUE]... [--apply REVIEW_ID] [--json]
  action --manage PLAN answer --set wait=ID --set choice=LABEL [--apply REVIEW_ID] [--json]
  action --manage PLAN submit-form --set wait=ID --set field.KEY=VALUE ... [--apply REVIEW_ID] [--json]
  action --manage PLAN cancel-wait --set wait=ID [--apply REVIEW_ID] [--json]
  action --inspect PLAN [--json]
  action [--remote ADDR] PLAN ACTION [EVENT_ID] [--json]
  package list [QUERY] [--refresh]
  package install ID [--apply PLAN] [SCOPE]
  package skill list [SCOPE]
  package skill install DIRECTORY [--apply PLAN] [SCOPE]
  package skill uninstall NAME --apply DIGEST [SCOPE]
  package bundle list
  package bundle forget ID --apply DIGEST
  data request FILE|-
  data list SCOPE
  data search SCOPE QUERY
  data artifacts
  data upload FILE MEDIA_TYPE TTL_SECONDS
  data analyze ID
  data download ID OUTPUT
  data media submit PROVIDER image|video JOB_UUID PROMPT
  data media status|cancel|revoke JOB_UUID
  data media download JOB_UUID OUTPUT
  voice PROVIDER --consent [--rate 16000|24000] [--input FILE|-] [--output FILE|-] [--interrupt-after FRAMES]
  computer PROVIDER --consent --surface FILE --observe ID [--observe ID ...] [--operate ID ...]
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

### Packages and skills

`nuo package list` searches the signed catalog by ID, kind, display name,
publisher or description. Use `--refresh` to request a fresh signed index.
The catalog client verifies the index before use. Every operation on installed
packages goes through local owner IPC with a Wire 54 server. All commands
accept `--json` for scripts.

```sh
nuo package list skill --refresh
nuo package install PACKAGE_ID
nuo package install PACKAGE_ID --apply PLAN
```

The first install command previews the full plan in dependency order.
Review the publisher, endpoint, permissions, exported operations, file names,
digests, existing versions and any skill instructions. Use the **top-level**
`expected_plan` from that preview as `PLAN`. Confirmation installs the
reviewed dependencies and approves the native packages in the plan.
Changed catalog or installation state requires a new review. If a later
package fails, earlier installed packages remain available. Review again
before retrying. Installing a workflow leaves scheduling to the owner.

A local skill folder contains `SKILL.md` and its companion files. Previewing
the folder shows its destination, instructions and file digests.

```sh
nuo package skill install ./review --project .
nuo package skill install ./review --project . --apply PLAN
nuo package skill list --project .
nuo package skill uninstall review --project . --apply DIGEST
```

Use the same scope at each step. For removal, use the installed skill's
`digest` from the list. The server preserves locally modified files and
refuses to replace unmanaged directories.

| Skill scope | Destination |
| --- | --- |
| Default | Server user data directory under `skills/` |
| `--shared` | User `.agents/skills/` shared with compatible tools |
| `--project DIR` | `DIR/.nuo/skills/` |
| `--project DIR --shared` | `DIR/.agents/skills/` |
| `--agent ID` | Server user data directory under `roles/ID/skills/` |

A catalog install uses the selected scope for its skills. Other packages
keep their native destinations. A bundle records the installed members and
their digests. Run `nuo package bundle list`, then
`nuo package bundle forget ID --apply DIGEST` with the bundle's digest to
remove its receipt. Each member retains its own installation and permissions.

### Local data management

Start a matching local server first. Each command returns one JSON value over
native owner IPC. WebSocket connections cannot manage data. Files are opened
on the client. Use `nuo data request FILE` for a single strict JSON request
(up to 2 MiB) or `-` to read it from stdin.

#### Knowledge

This example gives the `analyst` role access to one document. A collection
name uses lowercase ASCII letters, digits and single internal hyphens
(up to 96 bytes). A collection holds up to 256 documents of 128 KiB each.

```sh
echo '{"kind":"documents","request":{"action":"put","scope":"manual","document":{"id":"refund","source":"policies/refund.md","text":"Refund code ALPHA-716","readers":[{"role":"analyst"}]}}}' | nuo data request -
nuo data list manual
nuo data search manual "refund code"
```

The last two commands show the owner's view. To enable automatic retrieval,
include the following in the role manifest and start a new thread.

```toml
[retrieval]
auto = true
producers = ["knowledge:manual", "artifacts"]
max_latency_ms = 5000
budget_tokens = 1024
```

Use `{"session":"SESSION_ID"}` for a single thread grant. A matching role
**or** session grants access. Replace the reader list with `[]` to withdraw
all grants. Run this example only on the test document.

```sh
echo '{"kind":"documents","request":{"action":"set_readers","scope":"manual","id":"refund","readers":[]}}' | nuo data request -
```

#### File analysis

```sh
nuo data upload numbers.txt text/plain 3600
nuo data artifacts
nuo data analyze ID
nuo data download ID verified-copy.txt
```

Use the upload response's `id` in place of `ID`. Files can be up to 256 MiB.
The lifetime is 1 to 2,592,000 seconds. Downloads verify the complete SHA-256
before creating the output. Choose an unused name in an existing directory
on a filesystem supporting hard links.

To authorize analysis, save the following as `grant.json`, substitute the ID
and run `nuo data request grant.json`.

```json
{"kind":"artifact","request":{"action":"grant","id":"ID","reader":{"role":"analyst"}}}
```

Enter `Summarize artifact:ID` in the authorized chat. Separate the handle
from other text with whitespace. The first valid handle selects one file.
The model receives a reference and bounded statistics. Text summaries count
LF-separated lines including an unterminated final row. A single column of
signed 64-bit integers also produces a minimum, maximum and exact decimal sum.
Use `revoke` with the same reader to withdraw a grant. Send
`{"kind":"artifact","request":{"action":"purge_expired"}}` to reclaim expired
objects and abandoned uploads. Unfinished uploads expire after one hour.

#### Generating images and videos

Install a [media provider](../../../nuo-lib/examples/media/README.md) and
authorize its exact API root in the local server's `media.toml`. Use a fresh
lowercase UUIDv4 for each job. Save the ID before submitting. These commands
use local owner IPC and return JSON.

```sh
job=$(python3 -c 'import uuid; print(uuid.uuid4())')
nuo data media submit studio-media image "$job" "Teal background"
nuo data media status "$job"
# Once the status is ready, choose a new output filename.
nuo data media download "$job" preview.png
nuo data media revoke "$job"
```

For a video, use `video` and an `.mp4` output. Use `nuo data media cancel "$job"`
to stop a pending job. Cancellation blocks local delivery immediately.
`cancel_confirmed` reports the upstream acknowledgement when available.
Revocation removes local access without asking the upstream to stop.
Neither operation removes copies already downloaded.

Retry a lost CLI response with the same ID and identical parameters.
The server continues polling after a restart. Changing the prompt, kind or
provider requires a new ID. An ambiguous submission is never sent twice.
The service can still charge for a request when a local job fails.

Prompts on the command line may appear in process listings and shell history.
To avoid passing the prompt on the command line, use `nuo data request -`
with a single JSON value from a trusted process.

```json
{"kind":"media","request":{"action":"submit","id":"a1c4fab2-e113-4271-9f6a-2c699c85ff97","provider":"studio-media","kind":"video","prompt":"Teal background"}}
```

The local server stores an unsubmitted prompt privately. After dispatch
it keeps a request fingerprint for deduplication. Each download page
requires a live grant for the original provider revision. The generic
`data download` and `data artifacts` commands cannot access generated files.

#### Role memory

Use a real thread ID from `nuo thread ls --json` and the role bound to it.
The server resolves the stored memory scope, including the project root
when required. Send each request separately with `nuo data request`.

```json
{"kind":"memory","request":{"action":"export","session":"SESSION_ID","role":"analyst","limit":20}}
```

The first page includes profile entries. Copy a non-null `next` into
`after` for the next page. Pages contain up to 50 exchanges with an 8 MiB
exchange budget. Use `status` with the binding alone to inspect counts.
`delete` additionally requires an exchange `id`. `clear` affects the entire
bound scope. `retain` takes `seconds` from 1 through 31,536,000. All three
mutations require `"confirm":true`. A longer lifetime applies to future
writes and cannot revive expired data.

Revocation and deletion affect subsequent reads. Prior model requests,
answers, saved conversations and backups can still contain material already
disclosed. Keep exported data private.

### Streaming voice

Install a [voice provider](../../../nuo-lib/examples/voice/README.md) and
authorize its API root in the local server's `voice.toml`. Each call uses a
dedicated local owner IPC connection. `--consent` permits sending this call's
audio to the selected provider. The client opens the streams only after the
server accepts the requested format.

Use headerless signed 16-bit little-endian mono PCM. Both directions use the
same sample rate. Each 20 ms frame contains 640 bytes at 16,000 Hz (default)
or 960 bytes at 24,000 Hz. An incomplete final frame is an error.

```sh
nuo voice studio-voice --consent --input speech.pcm --output reply.pcm
nuo voice studio-voice --consent --rate 24000 --interrupt-after 25 \
  --input speech-24k.pcm --output first-half-second.pcm
```

Choose an unused output filename. Omitting `--input` or `--output`, or passing
`-`, selects standard input or output. Redirect these streams to regular files
or, on Unix, use pipes. The command does not control the system microphone or
speakers. An external program that supplies audio can start recording before
the CLI reads its input. Shell redirection can also truncate a file before the
command runs.

The client paces capture at one frame every 20 ms and waits for acknowledgement
before reading another frame. Playback progresses independently. Input EOF
finishes capture and lets the provider finish its reply. `--interrupt-after N`
ends the call once the client has written N reply frames. Press Ctrl+C to
cancel. Interruption, cancellation, lost access or a broken connection stops
both streams. Audio already written to files or buffered by another process
may remain. To resume, start a new call and give consent again.

### Controlled computer use

Start a matching Wire 54 daemon and follow the [isolated form example](../../../nuo-lib/examples/computer-use/README.md)
to install the provider and authorize its endpoint in `computer.toml`.
In the same instance, run this command from the `nuo-lib` directory.

```sh
nuo computer studio-computer --consent \
  --surface examples/computer-use/surface.json \
  --observe note --observe ready --operate note --operate ready
```

The CLI loads one local JSON form up to 16 KiB. Its 72 columns and 16 rows
describe an isolated character grid. No host windows, desktop capture, input
devices or shell commands are available. Only local owner IPC is accepted.
The daemon receives the complete form. The provider sees its ID and only the
controls selected with `--observe`, including their labels, rows and values.
Use `--operate` to allow proposals for specific observed controls. Omit it
for observation only. `--consent` covers this session's disclosure.

Use a separate row from 0 through 15 for each control in the
[form file](../../../nuo-lib/examples/computer-use/surface.json). Labels and
text values use printable ASCII, up to 24 and 40 characters respectively.
Checkboxes occupy columns 0 through 2, excluding the printed row number.

The canvas and local review prompts appear on stderr. Read the control ID,
row, and exact proposed text or checkbox coordinates in `LOCAL REVIEW`.
The form may contain untrusted text. Type commands on stdin only after
checking the local prompt. Keep stdin under your control.

| Input | Effect |
| --- | --- |
| `approve TICKET` | Approve one change with the complete current ticket before it expires. |
| `takeover` | Disconnect the provider and continue manually on the same form. Automation cannot resume. |
| `click ID` | In manual mode, toggle the named checkbox. |
| `text ID VALUE` | In manual mode, replace the named text field. Use a trailing space after the ID for an empty value. |
| `finish` | End the session and return the last confirmed form. |

The server allows up to 32 provider changes and gives each approval ticket
up to 30 seconds. Manual mode allows five minutes between commands.
Ctrl+C or input EOF disconnects. There is no automatic retry. Normal completion
writes the complete final form as one JSON value to stdout. The input file
remains unchanged. Both local output streams can contain private fields.

### Workflow lifecycle

Use `nuo action --manage PLAN` locally for current settings, charges and
retained reports. Add `pause`, `edit`, `resume` or `archive` to preview that
operation. Repeat the same arguments with the returned `--apply REVIEW_ID`.
Edit only while paused. Supply repeated `--set KEY=VALUE` options, including
`plan.prompt` for the objective. Set `plan.every_secs` before the first run
with `plan.max_cost_nano_usd` to opt into periodic work. Resume may dispatch
immediately. Archive retains existing history and server-wide grants.

### Waiting for an owner response

Set `--set plan.human_wait_secs=3600` on setup or a paused edit to allow
up to an hour for a response. The allowed range is 1–86400 seconds.
On the daemon's machine, use `nuo action --manage PLAN` to read the
question, deadline, wait ID and available choices. Preview one response
with the exact label, quoting arguments that contain spaces.

```sh
nuo action --manage PLAN answer --set wait=ID --set "choice=Exact label"
nuo action --manage PLAN cancel-wait --set wait=ID
```

Choose one operation. Check the preview and repeat the same command
with `--apply REVIEW_ID`. Answering may resume work and incur charges.
Cancelling ends the current run and retains existing charges. After a
timeout or lost reply, inspect the current wait again before taking action.
The CLI stops offering answer and cancellation commands when the wait closes.
If the question, selection or confirmation phase changes, refresh the plan
and preview the response again.
These operations require the owner's local IPC connection.

### Submitting a workflow form

Run `nuo action --manage PLAN` to see the current wait ID, deadline and
field requirements. Use `submit-form` for a form. Supply every field once,
using its key and the exact option label or a decimal integer such as `3`.
Quote arguments that contain spaces. For the dispatch example, replace
`WAIT_ID` with the current ID and preview the request.

```sh
nuo action --manage dispatch-example submit-form --set wait=WAIT_ID \
  --set field.team=Orchid --set field.units=3 --set field.priority=Urgent
```

Check every value and repeat the same command with `--apply REVIEW_ID`
from that preview. Changes require a fresh preview. The local owner can
also use `cancel-wait` with a separate review. After expiry, cancellation
or submission, inspect the plan again. Resuming may incur charges.
Keep secrets out of forms. Shell history and process arguments can expose
the values, and the workflow receives them and may share them in reports.

### Workflow diagnostics

Run `nuo action list` to find the schedule and its declared actions.
Each entry shows the workflow strategy and ABI. ABI 2 orchestrates read-only
agents. ABI 3 adds direct read-only tool calls and questions during live
sessions. ABI 4 also accepts optional JSON results up to 16 KiB from successful
tool calls. Background runs without an owner response window return no choice.
Agents and tools require separate permission. Answers grant no write access.

Run `nuo action --setup` locally to list installed workflow presets with
a trigger, including the declared keys and defaults. Use repeated
`--set KEY=VALUE` options to override them on both preview and apply.
For example, `--set ttl_secs=7200 --set plan.notify=high` changes Scout's
evidence lifetime and the server notification policy. Record indices start
at 1. Use `--json` to read `manifest.inputs` and `input_defaults`.

Supply a workflow digest, unused plan ID and saved thread ID
to preview a manual plan. Review server-wide grants and costs. Repeat the
same arguments with `--apply REVIEW_ID` to save. In JSON, a null `confirm`
on an unapplied preview means prerequisites need attention. Check
`confirm_expires_at` when present. The CLI rejects an expired approval
or a reply for different setup inputs, including in JSON mode. Setup and
management reviews may include `execution.abi` and `execution.strategy`
when the server can read the revision. The review includes private plan
inputs. Keep it local. Use a separate trigger action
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

## Streaming a headless conversation

Use a configured chat connection or try the [local Studio Chat example](../../../nuo-lib/examples/conversation/README.md). Run both prompts from the same project with the same role.

```sh
nuo --headless --json -p 'Remember MINT'
nuo --headless --json --resume -p 'What did I ask you to remember?'
nuo thread ls --json
```

`--resume` selects the latest matching conversation. Check `session_init.session_id` against the intended thread. The `provider` field names the connection. The host sends prior turns to the configured provider when you continue. Omit `--resume` to start a separate conversation.

Each line on standard output is a JSON event. Display `text_delta.delta` as it arrives. Treat the answer as complete only after `round_completed` and a successful exit. Its `response` already includes the deltas. A stopped, superseded or failed round can leave partial text on standard output.

During a headless run, Ctrl+C requests an interrupt and waits up to five seconds for the host to confirm it. A confirmed user interrupt produces `round_interrupted` with `reason` set to `user` and a nonzero exit. If confirmation times out, inspect the thread before retrying. Closing the client alone can leave work running on the server.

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
- context & tools: `/tools`, `/context`, `/permissions`
- controls: `/auto-approve`, `/confinement`, `/language`, `/unattended`
- inspection: `/help`, `/status`, `/stats`, `/trace`, `/export`

Press `Alt-k` to open the command palette for **MCP servers** and **Skills**.
In **MCP servers**, press `Space` to toggle a server or `r` to reconnect it.
In `/tools`, press Enter to inspect the selected tool and its provider.

Use `/help` or `F1` inside the TUI for the current command list and usage.

# AI Scenarios P3-H · Controlled Computer Use Acceptance

2026-12-27 14:54:46 (SGT) · Linux x86_64 · [Previous round](ai-scenarios-p3g-2026-12-27.md) · [Next: Third-Party Plugin Isolation Acceptance](ai-scenarios-p3i-2026-12-27.md)

**`computer-use` advanced from L0 to L3 on an isolated terminal form surface.** This single run passed 199 checks and 19 minimum level requirements. All 178 results from P3-G remained passing, with 5 new protocol checks, 11 runtime checks, and 5 standalone plugin process tests added. Across 25 scenarios, 12 reached L3, 12 reached L2, and only `marketplace` remained at L0.

[Markdown report](../../../../nuo-lib/target/conformance/p3h-20261227T064306Z/report.md) · [JSON report](../../../../nuo-lib/target/conformance/p3h-20261227T064306Z/report.json) · [Local example](../../../../nuo-lib/examples/computer-use/README.md) · [CLI flags](../../reference/commands.md#controlled-computer-use) · [Wire 52](../../../../nuo-lib/docs/reference/wire-52.md) · [Provider interface](../../../../nuo-server/docs/how-to/provider-plugins.md#controlled-computer-use)

## Upgrade and Trial Run

**Wire 52 is handshake-incompatible with Wire 51.** Two new messages, `Computer` and `ComputerEvent`, were added. Stop the old daemon, upgrade the daemon, CLI, Desktop, and external clients together, and restart. No session database migration is needed. Existing providers may omit `[computer]`. Rust callers explicitly constructing `ProviderPluginManifest` must set `computer: None` or provide model declarations.

Follow the [local example](../../../../nuo-lib/examples/computer-use/README.md) to start the loopback service, create an isolated instance, install `studio-computer`, and authorize its base URL in Server's `computer.toml`. After reviewing which fields to share, run the command below from `nuo-lib` with the same `NUO_HOME`.

```sh
nuo computer studio-computer --consent \
  --surface examples/computer-use/surface.json \
  --observe note --observe ready --operate note --operate ready
```

- CLI reads the local file and sends the full form to the local daemon. The provider sees only the form ID and the ID, row index, label, type, and value of `note` and `ready`. Omit both `--operate` flags for read-only observation. `--consent` authorizes only this single sharing session.
- Inspect the target control and exact mutation under `LOCAL REVIEW`. To approve, type the full current `approve` command. The example first proposes setting row 1 to `Packed`, then clicking the checkbox on row 3. Every action requires a fresh ticket.
- Enter `takeover` to take manual control. Once the `Manual control` prompt appears, you can run manual commands such as `text private Updated by owner` and `click ready`. `finish` keeps confirmed edits and discards pending proposals.
- On clean completion, the full form JSON is written to stdout while the source file stays untouched. The terminal view and approval prompts go to stderr. Both outputs include private fields. Ctrl+C, closed stdin, abnormal disconnect, or timeout cancels the session without emitting a final result.

## Evidence From This Round

| Area | Verified behavior |
| --- | --- |
| [Form contract](../../../../nuo-lib/crates/nuo-protocol/src/computer.rs) | 72 columns by 16 rows; control IDs and row indices are each unique. Clicks may only hit the first three cells of the target row's checkbox, and text may only be written to the specified text field. The operable scope must be a subset of the observable scope. |
| [Local CLI](../../../src/transport/computer.rs) and [argument tests](../../../src/cli.rs) | Accepts only regular JSON files up to 16 KiB. Verifies every proposal, ticket, full mutation result, and last confirmed state on takeover. Refuses to treat a form command preceded by `--remote` as a chat prompt. |
| [Grants](../../../../nuo-server/src/providers/grants.rs) and [session control](../../../../nuo-server/src/computer/mod.rs) | Accepts only an exclusive owner IPC connection. Grants must match an installed declarative plugin and exact base URL. Re-checks grants and plugin digest before sharing, before applying, and while waiting. Takeover disconnects upstream first, permitting only local manual actions and finish thereafter. |
| [Observation and approval](../../../../nuo-server/src/computer/flow.rs) | Each observation has a unique ID and accepts at most one response. Tickets are delivered only to the local owner, binding the base state and exact action so approval cannot alter arguments. Rejects stale observations, ticket replays, out-of-bounds actions, and a second proposal while approval is pending. |
| [Five standalone plugin process tests](../../../../nuo-server/tests/e2e/computer.rs) | Installs the plugin on a real daemon. Verifies observable scopes, step-by-step edits, remote and shared-connection rejection, missing consent, revocation, out-of-bounds actions, takeover, disconnects from either side, and cross-session replay. |

Separately tested read-only mode, step-by-step approval, takeover during the second approval to edit a private field, early finish, Ctrl+C, stdin EOF, revocation, and the 30-second approval timeout in a `--zero-tcp` isolated instance using the real CLI and [loopback service](../../../../nuo-lib/examples/computer-use/demo_service.py), checking the full output JSON and source file bytes. Nine standalone Unix-socket peer tests also verified state checks when approval races with takeover or finish, plus rejection of forged outcomes.

After standalone IPC clients filled all 8 slots, a 9th session received `busy`. Takeover keeps holding its slot until finish, after which the slot is immediately reusable. After 32 consecutive approvals, the 33rd proposal is rejected. Swapping the plugin invalidates pending approvals, and an unresponsive provider closes after ~30 seconds. The [Node client](../../../../nuo-server/tests/daemon-smoke.mjs) also verified old-handshake rejection, thread control, monitoring, and subscriptions.

## Usage Boundaries

- Operation targets are limited to in-memory character forms supporting text boxes and checkboxes, with labels and text restricted to printable ASCII. System desktop, browser, keyboard/mouse, clipboard, command execution, and arbitrary file operations are not exposed. Commercial models, real desktops, and native Windows or macOS runtimes were not tested; L4 is not granted.
- Server connects via anonymous WebSocket. Base URLs require HTTPS, allowing HTTP only for loopback IPs. Chat, media, and voice grants do not substitute for `computer.toml`. Grants are re-checked roughly every 250 ms while waiting, so a brief removal and restoration may go unobserved. Revocation cannot retract data already transmitted.
- Proposal and approval waits each time out at 30 seconds, and manual mode closes after 5 minutes of inactivity. Disconnects do not auto-resume and no form history is retained. Each new session must re-specify the form, sharing scope, and consent.

## Rerunning and development baseline

Reports live in the local build directory; after cleaning, rerun per the [conformance guide](../../../../nuo-lib/conformance/README.md). `nuo-lib` CI requires `computer-use=L1`; Server CI also runs the CLI suite and requires `computer-use=L3`.

```sh
cd "$RUNNUO_WORKSPACE/nuo-lib"
python3 -B -m unittest discover -s conformance
python3 -B -m conformance --all \
  --require stock-audit=L3 --require conversation=L2 --require monitoring=L2 \
  --require review=L2 --require declarative-view=L2 --require answer-review=L2 \
  --require human-review=L3 --require autonomy=L2 --require business=L2 \
  --require rag=L3 --require long-memory=L3 --require analysis=L3 \
  --require coding=L3 --require mcp=L3 --require application-ui=L3 \
  --require multi-model=L3 --require media=L3 --require voice=L3 --require computer-use=L3 \
  --output "target/conformance/p3h-$(date -u +%Y%m%dT%H%M%SZ)"
```

| Workspace | Baseline | Unit | Integration | Process |
| --- | --- | ---: | ---: | ---: |
| nuo-lib | `7e191d88` | 1056 | 32 | — |
| nuo-agent | `182cd969` | 536 | 3 | — |
| nuo-server | `8133f8cb` | 1255 | 12 | 53 |
| nuo-cli | `a761bdd9` | 2414 | 1 | 6 |
| nuo-desktop | `828090f0` | 118 | 1 | 2 |

Standard nextest suites across all five repositories passed 5,489 tests in total, overlapping with scenario conformance. The CLI history-search performance test took 258.7 ms on the first run, exceeding its 250 ms threshold; the original assertion was kept intact and the entire CLI unit suite passed on rerun with `-j 2`.

Also passed: 24 Python tests, formatting, architecture checks, all-target compilation, Clippy (warnings as errors), diff whitespace checks across all five repositories, and cross-compilation checks of `nuo-protocol` and `nuo-host` tests on Windows MSVC and macOS x86_64. Shared-library offline `cargo deny` passed, noting unused `BSL-1.0` in the license allowlist. An extra CLI build check with default features disabled also passed, noting that the `toml` dependency used by the interactive UI is unused in that configuration.

Commit hashes mark development baselines only; verification used local uncommitted sources. Lock-file digests and dependency info across all five repositories remain unchanged from P3-G, and Netune remains at `9be5585d`.

## Next Steps

P3-I should tackle `marketplace`. Define dependency, version-upgrade, and permission-change rules for third-party plugins, separating isolatable plugins from native tools that run under the host account. Then verify with a standalone test package that unauthorized reads, writes, and process spawns are blocked, and that execution is refused whenever required isolation cannot be provided.

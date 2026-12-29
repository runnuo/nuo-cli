# AI Scenarios P3-D · Custom Application UI Acceptance

2026-12-27 01:26:54 (SGT) · Linux x86_64 · [Previous round](ai-scenarios-p3c-2026-12-27.md) · [Next: Multi-Model Orchestration Acceptance](ai-scenarios-p3e-2026-12-27.md)

**Custom application UI `application-ui` advanced from L0 to L3.** Across 25 scenarios, 8 reached L3, 12 reached L2, and 5 remained at L0. Compared with P3-C, 13 checks were added while all 118 prior checks remained passing. This run passed 131 checks and 15 minimum level requirements; all other scenario levels remained unchanged.

[Markdown report](../../../../nuo-lib/target/conformance/p3d-20261226T172344Z/report.md) · [JSON report](../../../../nuo-lib/target/conformance/p3d-20261226T172344Z/report.json) · [Dispatch request example](../../../../nuo-lib/examples/application-ui/README.md) · [CLI command](../../reference/commands.md#submitting-a-workflow-form) · [Desktop usage](../../../../nuo-desktop/README.md) · [Form protocol](../../../../nuo-lib/docs/reference/durable-workflows.md#requesting-a-set-of-fields)

## What Was Delivered

ABI 4 workflows can request a set of required text, integer, and single-choice fields. The host generates a wait ID and deadline. The local owner verifies inputs in CLI or Desktop, and upon confirmation the workflow resumes its original task. Plugins can only declare fields; button behavior is provided by the client. Form responses never expand role or tool permissions.

The [dispatch request plugin](../../../../nuo-lib/crates/nuo-app-sdk/examples/dispatch_form.rs) only records requests and generates a report without actually shipping anything. To try it, install the example, set `plan.human_wait_secs=300`, trigger it, and run `nuo action --manage dispatch-example` to fetch the wait ID. You can open **Plugins → Workflows → Manage** in Desktop or preview in the CLI:

```sh
nuo action --manage dispatch-example submit-form --set wait=WAIT_ID \
  --set field.team=Orchid --set field.units=3 --set field.priority=Urgent
```

After reviewing, repeat the command with the preview token by adding `--apply REVIEW_ID`. On success, the report reads `Dispatch 3 units to Orchid (Urgent)`. General workflows may resume billable work afterward. Field values are delivered to the plugin and stored locally, and may appear in command history, process arguments, and shared reports. Do not enter secrets.

## Evidence and Boundaries

| Verification layer | Verified in this round |
| --- | --- |
| Shared contract | SDK and protocol check declarations of 1 to 8 fields, exact values, and human receipts. CLI and Desktop share [22 input vectors](../../../../nuo-lib/crates/nuo-conformance/vectors/form_submission.json) covering UTF-8 byte boundaries, invalid options, duplicate keys, missing fields, out-of-range integers, stale IDs, and receipt tampering. |
| Clients | CLI tests flags, text output, and JSON output. Desktop windowless tests click choice controls, preview, and confirm buttons, verifying displayed values, cost notices, and local-storage notices before confirmation. Switching waits, changing inputs, or timing out invalidates prior confirmations. |
| Host | [Durable wait](../../../../nuo-server/src/schedules/app/wait.rs) validates fields, deadlines, configuration, and authorization on both preview and submit. Accounts for the plugin's 512 KiB input cap before confirming. Re-verifies confirmed fields and authorization on resume. Submit, timeout, and cancel are mutually exclusive via ledger version checks. |
| Standalone plugin | [Two process tests](../../../../nuo-server/tests/e2e/schedules/app/form.rs) verify and install the WASM package, then configure and trigger the schedule via CLI over local IPC. Restarting mid-wait preserves the form, and restarting after completion keeps a single history entry. WebSocket clients cannot confirm even with a preview token. Mutated values, mixed cancel tokens, and replays are all rejected. No state is written after timeout. |

This run used Linux x86_64 and loopback models; the example itself makes no additional model requests. Real process paths cover CLI and Server, while Desktop uses windowless widget tests. Shared protocol, host, app SDK, and conformance test code passed Windows MSVC and macOS x86_64 cross-compilation checks. Native cross-platform execution, physical displays, and arbitrary frontend scripts were not verified; L4 production status is not granted.

## Upgrade Notes

- Upgrade the SDK, Server, and answering clients together before using forms. ABI 4 adds `Action::AwaitForm` and optional `Receipt.human_form`. Answers are string maps, with integers encoded as canonical decimal strings. Existing multiple-choice encodings are unchanged; older clients cannot render new forms.
- When recompiling Rust callers, explicit `Receipt` constructors must add `human_form: None`, and direct `HumanWait` constructors must add `fields: vec![]`. Exhaustive matches must handle the new action, operation, and reply variants.
- Waits must be explicitly enabled on the schedule; otherwise the workflow immediately receives a human receipt with `ok=false`. Interactive tool entry points do not support durable forms. Cancellation requires a separate preview; re-inspect the schedule after a timeout or disconnect error.

## Rerunning and development baseline

The full combination requires all five sibling workspaces and local dependencies; see the [conformance guide](../../../../nuo-lib/conformance/README.md). Reports live in the local build directory and must be regenerated after cleaning. In single-repo CI, jobs covering shared protocol and contracts require `application-ui=L1`; L3 additionally requires host, both clients, and standalone install tests passing in the same run.

```sh
cd "$RUNNUO_WORKSPACE/nuo-lib"
python3 -B -m unittest discover -s conformance
python3 -B -m conformance --all \
  --require stock-audit=L3 --require conversation=L2 --require monitoring=L2 \
  --require review=L2 --require declarative-view=L2 --require answer-review=L2 \
  --require human-review=L3 --require autonomy=L2 --require business=L2 \
  --require rag=L3 --require long-memory=L3 --require analysis=L3 \
  --require coding=L3 --require mcp=L3 --require application-ui=L3 \
  --output "target/conformance/p3d-$(date -u +%Y%m%dT%H%M%SZ)"
```

| Workspace | Baseline | Unit | Integration | Process |
| --- | --- | ---: | ---: | ---: |
| nuo-lib | `7e191d88` | 1043 | 32 | — |
| nuo-agent | `182cd969` | 531 | 3 | — |
| nuo-server | `8133f8cb` | 1235 | 12 | 53 |
| nuo-cli | `a761bdd9` | 2400 | 1 | 6 |
| nuo-desktop | `828090f0` | 118 | 1 | 2 |

Standard nextest suites across all five repositories passed 5,437 tests in total. The table shows actual pass counts; some tests also run under scenario conformance. All five repositories passed formatting, architecture checks, all-target compilation, Clippy, and diff whitespace checks. All 20 Python runner tests passed. Offline dependency checks for `nuo-lib` passed, with `cargo deny` noting unused `BSL-1.0` in the allowlist.

Commit hashes identify baselines only. Conformance used local uncommitted sources and path patches. All five lock-file digests match P3-C, and Netune remains at `9be5585d`; see `workspaces` in the JSON report for exact resolutions.

## Next Steps

Remaining L0 scenarios are `multi-model`, `media`, `voice`, `computer-use`, and `marketplace`. P3-E should tackle `multi-model` next, using two controllable model providers to verify per-step data-disclosure permissions and price budgets, then simulating price hikes, service denials, and revocations to verify fallback happens only when authorized and within budget, and confirming unauthorized providers never receive requests.

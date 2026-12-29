# AI Scenarios P4-D · Multi-Agent Collaboration Acceptance

2026-12-27 16:53:52 (SGT) · Linux x86_64 · [Previous round](ai-scenarios-p4c-2026-12-27.md) · [Next round on automated workflows](ai-scenarios-p4e-2026-12-27.md)

**Multi-agent collaboration (`collaboration`) advanced from L2 to L3.** All 244 checks and 22 minimum level requirements passed. The 235 P4-C checks still pass. This round adds four runtime checks and five standalone plugin process tests. Across 25 scenarios, 17 reached L3 and 8 reached L2.

[Markdown report](../../../../nuo-lib/target/conformance/p4d-20261227T085143Z/report.md) · [JSON report](../../../../nuo-lib/target/conformance/p4d-20261227T085143Z/report.json) · [Install and try Dispatch Desk](../../../../nuo-lib/examples/collaboration/README.md) · [Session limits](../../../../nuo-server/docs/how-to/execution-limits.md)

## What each agent receives

The [Dispatch Desk package](../../../../nuo-lib/examples/collaboration/plugin.toml) provides three roles and one [offline lookup tool](../../../../nuo-lib/crates/nuo-tool-sdk/examples/dispatch_notes.rs). Each test installs the package in a fresh instance, activates its members and resolves their runtime IDs by extension, revision and member. The owner approves the native tool and grants only the planner the exact delegated lookup.

For order `R17` the planner receives the order ID, looks up a date and an internal warehouse location, and returns only `2027-01-05`. The coordinator asks a reviewer with no tools to compare that date with `2027-01-06`. The final answer is `2027-01-05 on time`.

The [handoff tests](../../../../nuo-server/tests/e2e/collaboration/review.rs) check six model requests on the successful path. The private memo stays in the parent transcript. The warehouse location appears in the planner's tool receipt. The reviewer receives neither the order ID nor the private fields. Neither child has `spawn_agent`.

## Queued requests and revocation

The previous server could send a queued prompt to a reviewer after the owner revoked the role or after its installed files changed. With the same five process tests, the previous binary failed both queue cases and passed the other three. The updated binary passed all five in three consecutive runs.

- The [agent runtime](../../../../nuo-agent/crates/nuo-agent/src/interop/spawn/run.rs) waits for a shared child slot, then checks current host approval and the mounted parent's permission before starting foreground work or handing a job to the background dispatcher. Scheduled work keeps its own authorization callback.
- The [session host](../../../../nuo-server/src/composition/role_plugins.rs) verifies the installed package ID, pinned content digest and current approval. It serializes grant refreshes per session and publishes the refreshed catalog before releasing the lock on the new digests. Only reserved built-in roles may pass the identity check without an installed digest.
- Before building a child the runtime checks that the queued custom role still refers to the same template, even when the role has no tools. [Runtime tests](../../../../nuo-agent/crates/nuo-agent/src/interop/spawn/tests/scheduled.rs) hold the slot, poll a pending request and change grants. They also cover cancellation during authorization, release of capacity and unrelated catalog updates for built-in roles.

The [queue tests](../../../../nuo-server/tests/e2e/collaboration/queue.rs) hold a scheduled planner at the loopback provider while a CLI call submits a review in the same one-slot session. They wait for the CLI tool call event before changing access and releasing the planner.

| Process check | Observed result |
| --- | --- |
| Three-role handoff | The expected date and verdict reach the CLI. Each role sees its own transcript and tool set. |
| Missing delegation grant | The planner sees no lookup tool. Calling it by name fails and no dispatch record is returned. |
| Tool revoked after discovery | The owner revokes the tool after the planner receives its schema. The attempted call returns a refusal. |
| Reviewer revoked while waiting | The parent receives a failed tool result. After re-approval the reviewer sees only a newly submitted task with a different marker. |
| Reviewer replaced while waiting | Editing the installed role under the same ID blocks dispatch to both the queued and replacement definitions. |

## Rerunning and development baseline

The [catalog](../../../../nuo-lib/conformance/catalog.json) requires four contract, twelve runtime and five plugin checks in one run. The [level tests](../../../../nuo-lib/conformance/test_conformance.py) cover missing suites and unsuccessful checks. [Server CI](../../../../nuo-server/.github/workflows/ci.yml) now requires `collaboration=L3`.

```sh
cd "$RUNNUO_WORKSPACE/nuo-lib"
python3 -B -m unittest discover -s conformance
python3 -B -m conformance --suite contracts --suite agent --suite server --require collaboration=L3
```

See the [full workspace command](../../../../nuo-lib/conformance/README.md#verified-workspace-combination). The adjacent Optics checkout is 0.0.129. Desktop used the [temporary configuration from P3-I](ai-scenarios-p3i-2026-12-27.md#rerunning-and-development-baseline) to build against the locked 0.0.128 sources (`f455935c`) and matching native build. This left the checkout configuration, lockfiles and Netune pins untouched.

| Workspace | Baseline | Unit | Integration | Process |
| --- | --- | ---: | ---: | ---: |
| nuo-lib | `7e191d88` | 1062 | 32 | — |
| nuo-agent | `182cd969` | 539 | 3 | — |
| nuo-server | `8133f8cb` | 1268 | 12 | 53 |
| nuo-cli | `a761bdd9` | 2414 | 1 | 7 |
| nuo-desktop | `828090f0` | 118 | 1 | 2 |

Regular nextest profiles passed 5,512 tests, some of which overlap with the scenario checks. All 29 Python acceptance tests and 14 wire smoke checks passed. The five workspaces passed formatting, architecture, all-target compilation and Clippy with warnings denied. The CLI build with default features disabled passed with unused dependency warnings for `fastrand` and `toml`. Windows MSVC and macOS x86_64 test compilation passed for `nuo-protocol` and `nuo-host`. Offline `cargo deny` passed in the shared library with an unused `BSL-1.0` allowance.

The runs include local uncommitted sources. Recorded workspace commits and dependency metadata match P4-C. The reports are build artifacts and need regeneration after cleanup.

## Usage boundaries

The Linux tests used real CLI and server processes, local IPC, a native stdio tool, synthetic orders and a deterministic loopback model. The host separates transcripts. Explicit prompts and replies can still carry private data, and the coordinator must have the lookup permission to delegate it. These checks do not guarantee semantic redaction, OS isolation of the native tool or cancellation of prompts already delivered to a model. Remote CI and live commercial models were outside this run. No L4 claim is made.

## Next steps

P4-E can target `workflow`. Install a standalone automation package and verify that decisions, tool receipts and role dispatch respect the workflow version, spending limits and current grants.

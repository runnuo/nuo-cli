# AI Scenarios P4-G · Long-Running Task Acceptance

2026-12-27 17:52:59 (SGT) · Linux x86_64 · [Previous round](ai-scenarios-p4f-2026-12-27.md) · [Next round](ai-scenarios-p4h-2026-12-27.md)

**Long-running autonomous tasks (`autonomy`) advanced from L2 to L3.** All 290 checks and 23 minimum level requirements passed. The 274 P4-F checks still pass. This round adds three scheduler checks, five SDK decision checks and eight installed workflow process checks. Across 25 scenarios, 20 reached L3 and 5 reached L2.

[Markdown report](../../../../nuo-lib/target/conformance/p4g-20261227T095033Z/report.md) · [JSON report](../../../../nuo-lib/target/conformance/p4g-20261227T095033Z/report.json) · [Run Release Watch](../../../../nuo-lib/examples/autonomy/README.md) · [Durable wait behavior](../../../../nuo-server/docs/adr/0051-durable-workflow-questions.md)

## What survives a restart

The [standalone ABI 4 guest](../../../../nuo-lib/crates/nuo-app-sdk/examples/release_watch.rs) asks `explore` for a baseline reading. The owner can stop there or request a fresh check. The guest builds the second prompt from the original objective. Only the second decision to keep both readings updates state. The [SDK tests](../../../../nuo-lib/crates/nuo-app-sdk/tests/release_watch.rs) reconstruct these decisions from saved receipts, reject invalid sources, status words and answer sequences, and distinguish reviews from work that consumes another task.

The process tests install the package in disposable instances, use a loopback provider and query the real CLI and daemon. Each completed check reports five input tokens and one output token, priced at two and four nano-USD per token. The first 14 nano-USD charge survives a restart. A second completed check brings the total to 28. Both reviews belong to attempt 1.

## Regressions and compatibility

Two of the six [scheduler wait tests](../../../../nuo-server/src/schedules/app/wait.rs) failed before the fixes. All six passed afterward.

- A confirmed `No` could be replaced by the other valid label `Yes` in the stored record. Recovery now checks the exact chosen label against its saved binding. Changing or clearing the label cancels the attempt.
- A suspended event could fit the 512 KiB guest input limit and then exceed it when a choice was appended. The owner path now checks the encoded receipt with room for both timestamps before consuming a question. An oversized answer leaves cancellation available.
- A separate test confirms that an already saved decision cannot bypass expiry or a revoked grant while the worker is waiting to resume. Previous usage remains recorded.

**Upgrade note.** Pending questions and submitted forms retain their existing bindings. An older confirmed choice that has yet to be consumed lacks a binding to its exact label. The new server cancels that attempt during recovery. Let the worker consume such choices before upgrading where possible. The binding detects inconsistent records in trusted local storage. A process able to rewrite the database and its bindings is outside this scope.

## Process evidence

The [main tests](../../../../nuo-server/tests/e2e/schedules/autonomy.rs) compare provider requests with the owner ledger. The [decision tests](../../../../nuo-server/tests/e2e/schedules/autonomy/decisions.rs) and [limit tests](../../../../nuo-server/tests/e2e/schedules/autonomy/limits.rs) exercise the other outcomes.

| Check | Observed outcome |
| --- | --- |
| Two reviews | The daemon is killed at each wait and again after the final acknowledgement. Each wait retains its ID. Both expire at the original 120-second cycle deadline. The final state holds `amber` and `green`. |
| Interrupted second call | The provider holds its reply while the daemon is killed. The ledger keeps one settled charge and marks the second incomplete. Neither request is sent again. |
| Stop and discard | Stopping spends one task. Discarding spends two. Neither replaces earlier state. |
| Concurrent answers | Competing `Keep` and `Discard` confirmations produce one winning decision. Neither confirmation can be reused after restart. |
| Offline expiry | The second question expires with the daemon stopped. The stale answer fails and both charges remain. |
| Grant withdrawal | Removing dispatch authority cancels the first question. Restoring authority cannot revive it. |
| Budget exhaustion | Rechecking after a restart with the first charge already at the cap makes no further model request. |
| Plan edit | Raising the permitted task count invalidates the old final review. |

A separate manual run used a fresh local instance, the installed [preset](../../../../nuo-lib/examples/autonomy/example.toml), setup preview and confirmation, a manual trigger and two owner responses. All eight offline verification cases passed. The run finished successfully with two tasks and `{"baseline":"amber","follow_up":"green"}`.

## Rerunning and development baseline

The [catalog](../../../../nuo-lib/conformance/catalog.json) requires 4 contract checks, 9 runtime checks and 13 reference checks for `autonomy`. [Server CI](../../../../nuo-server/.github/workflows/ci.yml) now requires `autonomy=L3`. The [level tests](../../../../nuo-lib/conformance/test_conformance.py) cover suite selection and missing, skipped or failed evidence.

```sh
cd "$RUNNUO_WORKSPACE/nuo-lib"
python3 -B -m unittest discover -s conformance
python3 -B -m conformance --suite protocol --suite server --require autonomy=L3
```

The [full run](../../../../nuo-lib/conformance/README.md#verified-workspace-combination) includes both clients. Desktop used the [temporary P3-I configuration](ai-scenarios-p3i-2026-12-27.md#rerunning-and-development-baseline) with the locked Optics 0.0.128 sources (`f455935c`) and matching native build. The adjacent checkout is 0.0.129. Workspace configuration, lockfiles and Netune pins were preserved.

| Workspace | Baseline | Unit | Integration | Process |
| --- | --- | ---: | ---: | ---: |
| nuo-lib | `7e191d88` | 1063 | 43 | — |
| nuo-agent | `182cd969` | 539 | 3 | — |
| nuo-server | `8133f8cb` | 1272 | 12 | 53 |
| nuo-cli | `a761bdd9` | 2414 | 1 | 7 |
| nuo-desktop | `828090f0` | 118 | 1 | 2 |

Regular nextest profiles passed 5,528 tests with some overlap with scenario checks. All 40 Python tests and 14 wire smoke checks passed. Formatting, architecture checks, all-target compilation and Clippy with warnings denied passed in five workspaces. The CLI build without default features passed with unused dependency warnings for `fastrand` and `toml`. Windows MSVC and macOS x86_64 test compilation passed for `nuo-protocol`, `nuo-host` and the new SDK example and tests. Offline `cargo deny` passed with an unused `BSL-1.0` allowance.

The runs include local uncommitted sources. Recorded commits and dependency metadata match P4-F. The reports are build artifacts and need regeneration after cleanup.

## Usage boundaries

The tests exercise real process failures with short, controlled deadlines and simulated model replies. They do not measure multi-day availability, external provider billing or readiness for an actual deployment. No remote CI or production release ran. This Linux evidence supports L3 only.

## Next steps

P4-H can target event-driven tasks (`events`). Use an installed producer and consumer to verify that a change propagates once, gets acknowledged on consumption and stays within its authorized scope across restarts.

# AI Scenarios P4-H · Event-Driven Task Acceptance

2026-12-27 18:06:18 (SGT) · Linux x86_64 · [Previous round](ai-scenarios-p4g-2026-12-27.md) · [Next round](ai-scenarios-p4i-2026-12-27.md)

**Event-driven tasks (`events`) advanced from L2 to L3.** All 311 checks and 24 minimum level requirements passed. The 290 P4-G checks still pass. The catalog adds six runtime checks, six SDK decision checks and nine process tests. Across 25 scenarios, 21 reached L3 and 4 reached L2.

[Markdown report](../../../../nuo-lib/target/conformance/p4h-20261227T100301Z/report.md) · [JSON report](../../../../nuo-lib/target/conformance/p4h-20261227T100301Z/report.json) · [Run Inventory Relay](../../../../nuo-lib/examples/events/README.md) · [Signal and inbox semantics](../../../../nuo-server/docs/how-to/scout-events.md)

## Two independent workflows

An owner emits a signal on the `inventory` topic. The [producer](../../../../nuo-lib/crates/nuo-app-sdk/examples/stock_signal.rs) checks a synthetic inventory status and publishes a high-priority finding for `stock-a1` when the reading is `low` or `stocked`. A bulletin produces a separate normal-priority finding. A quiet reading updates the source report without publishing a finding.

The [subscriber](../../../../nuo-lib/crates/nuo-app-sdk/examples/stock_follow.rs) receives a source ID, attempt, timestamp and changed keys through an ABI 4 [change input](../../../../nuo-lib/docs/reference/app-v2.md#optional-change-input). It checks the source and the key list before requesting an independent reading. Its model receives the local objective. The producer's summary, URL and event ID stay out of that prompt. [SDK tests](../../../../nuo-lib/crates/nuo-app-sdk/tests/stock_events.rs) cover publication, key filtering, provenance, malformed receipts and task limits.

The scheduler saves each subscriber's event marker with its claim **before dispatch**. A skipped or interrupted attempt consumes that event. The owner's `schedule ack` moves a separate read position for retained alerts. Acknowledging an alert cannot advance a follower's progress, and successful processing leaves the inbox unread until the owner acts.

## Regressions and fixes

Four new regression tests failed on the old implementation and passed after the fixes.

- [Queued and running subscribers](../../../../nuo-server/src/schedules/tests/changes.rs) could use stale observations. The [event selector](../../../../nuo-server/src/schedules/events.rs) now attaches the exact selected batch to every text subscription. The [scheduler](../../../../nuo-server/src/schedules/mod.rs) rechecks it after the child returns, before a successful result can enter the subscriber's memory or inbox. A new upstream update remains available to the next claim.
- [Consumption marker tests](../../../../nuo-server/src/schedules/ledger/event_tests.rs) reproduced recovery accepting a missing marker. The [ledger](../../../../nuo-server/src/schedules/ledger.rs) now validates the marker against the trigger and active or latest completed attempt. It rejects missing, rolled-back or mismatched markers and zero change numbers. The storage format is unchanged. Valid clock-based records continue to load.

## Process evidence

The [installed pair](../../../../nuo-server/tests/e2e/schedules/events.rs), [scope tests](../../../../nuo-server/tests/e2e/schedules/events/edges.rs) and [recovery tests](../../../../nuo-server/tests/e2e/schedules/events/recovery.rs) use fresh local instances, the CLI, real daemons and a loopback provider. The tests count observed model calls and inspect independent source and follower ledgers.

| Check | Observed outcome |
| --- | --- |
| Offline burst and inbox | Recent duplicate IDs leave the latest signal unchanged. Only source attempts 1 and 3 change the key. Acknowledging alert 1 preserves alert 3. |
| Scope | Configuration rejects another session and a source without tracking. |
| Unrelated key | A bulletin consumes one attempt with zero model calls. Repeating it after restart causes no new follow-up. |
| Paused subscriber | On restart it consumes only the latest change, even after the operator has acknowledged both source alerts. |
| Independent subscribers | A second subscriber starts later and catches up. Each consumes the next change once. |
| Interrupted check | The daemon is killed with the model reply outstanding. The claim survives and a fresh change is required for another call. |
| Late workflow reply | A replacement reading cancels the old review. Only the new decision reaches state. |
| Late text reply | The superseded reply produces no tracked finding or inbox alert. The next review receives the current findings framed as untrusted evidence. |
| Invalid or quiet reading | Neither a failed reading nor a report alone starts a review. The next valid update triggers one check. |

A manual run verified six offline cases per package and matched the installed digests. The first `restock-1` signal produced `low` and then `ready`. After acknowledgement and restart the same ID was refused. A fresh `restock-2` produced another `low` and `changed=0`. The subscriber stayed at one attempt.

## Rerunning and development baseline

The [catalog](../../../../nuo-lib/conformance/catalog.json) requires 1 contract check, 7 runtime checks and 15 reference checks for `events`. [Server CI](../../../../nuo-server/.github/workflows/ci.yml) and the full combination now explicitly require `events=L3`. [Level tests](../../../../nuo-lib/conformance/test_conformance.py) verify that the server suite alone reaches L2 and that missing or unsuccessful reference checks prevent L3.

```sh
cd "$RUNNUO_WORKSPACE/nuo-lib"
python3 -B -m unittest discover -s conformance
python3 -B -m conformance --suite protocol --suite server --require events=L3
```

The [full run](../../../../nuo-lib/conformance/README.md#verified-workspace-combination) includes both clients. Desktop used the [temporary P3-I configuration](ai-scenarios-p3i-2026-12-27.md#rerunning-and-development-baseline) with locked Optics 0.0.128 sources (`f455935c`) and a matching native build. The adjacent checkout is 0.0.129. Workspace configuration, lockfiles and Netune pins were preserved.

| Workspace | Baseline | Unit | Integration | Process |
| --- | --- | ---: | ---: | ---: |
| nuo-lib | `7e191d88` | 1063 | 49 | — |
| nuo-agent | `182cd969` | 539 | 3 | — |
| nuo-server | `8133f8cb` | 1276 | 12 | 53 |
| nuo-cli | `a761bdd9` | 2414 | 1 | 7 |
| nuo-desktop | `828090f0` | 118 | 1 | 2 |

Regular nextest profiles passed 5,538 tests with some overlap with scenario checks. All 41 Python tests and 14 wire smoke checks passed. Formatting, architecture checks, all-target compilation and Clippy with warnings denied passed across five workspaces. The CLI build without default features passed with unused dependency warnings for `fastrand` and `toml`. Windows MSVC and macOS x86_64 compilation passed for `nuo-protocol` and `nuo-host` tests, both SDK examples and their tests. Offline `cargo deny` passed with an unused `BSL-1.0` allowance.

The runs include local uncommitted sources. Recorded commits and dependency metadata match P4-G. The reports are build artifacts and need regeneration after cleanup.

## Usage boundaries

The latest eligible change can replace earlier ones during downtime or cooldown. Topic deduplication covers the most recent 64 distinct producer IDs. Claims prevent replay after interruption, so processing can be skipped. A dispatched request can still incur costs if its result is discarded. The checks assume trusted local storage and do not guarantee delivery of every intermediate update. No external inventory system, live billing, remote CI or production deployment was involved.

## Next steps

P4-I can target local document retrieval (`local-search`) with an installed reader. Verify that completed, valid citations survive when another reader fails or times out, and exclude incomplete or unauthorized sources.

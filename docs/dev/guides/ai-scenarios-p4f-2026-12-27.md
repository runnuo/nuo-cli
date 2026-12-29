# AI Scenarios P4-F · Enterprise Business Automation Acceptance

2026-12-27 17:36:51 (SGT) · Linux x86_64 · [Previous round](ai-scenarios-p4e-2026-12-27.md) · [Next round](ai-scenarios-p4g-2026-12-27.md)

**Enterprise business automation (`business`) advanced from L2 to L3.** All 274 checks and 23 minimum level requirements passed in the full run. The 260 P4-E checks still pass. The 14 additions cover approval preview, three SDK decisions and ten process tests. Across 25 scenarios, 19 reached L3 and 6 reached L2.

[Markdown report](../../../../nuo-lib/target/conformance/p4f-20261227T093443Z/report.md) · [JSON report](../../../../nuo-lib/target/conformance/p4f-20261227T093443Z/report.json) · [Run Order Desk](../../../../nuo-lib/examples/business/README.md) · [Write approval contract](../../../../nuo-lib/docs/reference/durable-workflows.md#integrating-approval-gated-side-effects)

## From draft to receipt

1. The owner installs a [standalone ABI 4 workflow](../../../../nuo-lib/examples/business/plugin.toml), reviews a one-run plan and submits a form over local IPC. The [guest](../../../../nuo-lib/crates/nuo-app-sdk/examples/order_draft.rs) accepts a reference such as `PO-000017`, a SKU of `A1` or `B2`, and 1–100 units. Its only successful result is a saved draft. It uses zero model tasks.
2. A [separate owner program](../../../../nuo-lib/crates/nuo-host/examples/order_approval.rs) cross-checks the [completed schedule and live plan](../../../../nuo-lib/crates/nuo-host/examples/order_approval/source.rs). The owner sees the exact order, destination, workflow revision, session, attempt, completion time and expiry. Repeating the same preview reuses its UUID and original 15-minute deadline.
3. Applying that ID rechecks the plan and draft. The [journal](../../../../nuo-lib/crates/nuo-host/src/workflow.rs) persists `uncertain` before invoking the [adapter](../../../../nuo-lib/crates/nuo-host/examples/order_approval/target.rs). The [simulated order system](../../../../nuo-lib/examples/business/order_target.py) enforces one decision per UUID and one applied order per business reference in SQLite.
4. A matching receipt proves delivery. If the reply is lost, the owner can query the original UUID. Only a durable rejection permits a new decision after dispatch. Missing evidence keeps the original claim open and blocks resubmission.

The [approval contract](../../../../nuo-lib/crates/nuo-protocol/src/workflow/effect.rs) allows a non-consuming check of a pending preview. The destination is part of the immutable request. The [loopback host test](../../../../nuo-lib/crates/nuo-host/tests/integration/main.rs) changes policy after a disconnect and verifies that recovery still requires the original endpoint, operation ID and contents.

## Process evidence

The [installed form test](../../../../nuo-server/tests/e2e/schedules/business.rs), [approval tests](../../../../nuo-server/tests/e2e/schedules/business/orders.rs) and [recovery tests](../../../../nuo-server/tests/e2e/schedules/business/recovery.rs) use disposable instances, a real daemon and CLI, the separately built owner executable and a Python peer. They inspect the peer independently of the journal.

| Check | Observed outcome |
| --- | --- |
| Owner form | The same wait survives restart. Changing any field invalidates confirmation and replay fails. A successful submission creates only the draft. |
| Concurrent decisions | Two previews return one ID. Only one of two concurrent apply commands succeeds. |
| Revocation | A revoked ID cannot submit, override parameters or replace a later approval. |
| Compatible upgrade | A new workflow pin invalidates the old approval even when the completed checkpoint retains the old revision. |
| Interrupted adapter | Killing the adapter after the peer commits leaves an uncertain claim. Restart and lookup recover the receipt without rewriting the database. |
| Incorrect receipt | A mismatched quantity and an offline lookup both leave the operation uncertain. |
| Missing evidence | Lookup returns unknown and leaves an absent database absent. |
| Definitive rejection | The original UUID stays rejected. A new preview and confirmation are required. |
| Removed plan | Repeated reconciliation of a lost reply succeeds after the plan and daemon are gone. |
| Changed snapshot | A modified quantity blocks both dispatch and reconciliation until the original snapshot is restored. |

[SDK tests](../../../../nuo-lib/crates/nuo-app-sdk/tests/order_draft.rs) also check malformed values and forged or duplicate receipts. The [target tests](../../../../nuo-lib/conformance/test_order_target.py) reproduced a redirected database path and now require both lookup and submission to refuse existing nonregular files, including dangling symlinks. A manual check using a stalled owner command confirmed that the adapter stopped waiting after ten seconds.

## Rerunning and development baseline

The [catalog](../../../../nuo-lib/conformance/catalog.json) requires 6 contract checks, 10 runtime checks and 13 reference checks for `business`. [Server CI](../../../../nuo-server/.github/workflows/ci.yml) now requires `business=L3`. [Level tests](../../../../nuo-lib/conformance/test_conformance.py) verify that a missing suite or unsuccessful reference check prevents acceptance.

```sh
cd "$RUNNUO_WORKSPACE/nuo-lib"
python3 -B -m unittest discover -s conformance
python3 -B -m conformance --suite contracts --suite protocol --suite server --require business=L3
```

The [full run](../../../../nuo-lib/conformance/README.md#verified-workspace-combination) includes both clients. Desktop used the [temporary P3-I configuration](ai-scenarios-p3i-2026-12-27.md#rerunning-and-development-baseline) with locked Optics 0.0.128 sources (`f455935c`) and a matching native build. The adjacent checkout is 0.0.129. Workspace configuration, lockfiles and Netune pins were preserved.

| Workspace | Baseline | Unit | Integration | Process |
| --- | --- | ---: | ---: | ---: |
| nuo-lib | `7e191d88` | 1063 | 38 | — |
| nuo-agent | `182cd969` | 539 | 3 | — |
| nuo-server | `8133f8cb` | 1269 | 12 | 53 |
| nuo-cli | `a761bdd9` | 2414 | 1 | 7 |
| nuo-desktop | `828090f0` | 118 | 1 | 2 |

Regular nextest profiles passed 5,520 tests with some overlap with scenario checks. All 39 Python tests and 14 wire smoke checks passed. The five offline workflow cases passed and the verified digest matched the installed package. Formatting, architecture checks, all-target compilation and Clippy with warnings denied passed across five workspaces. The CLI build without default features passed with unused dependency warnings for `fastrand` and `toml`. Windows MSVC and macOS x86_64 compilation passed for `nuo-protocol` and `nuo-host` tests and the owner example. Offline `cargo deny` passed with an unused `BSL-1.0` allowance.

A separate three-suite run overlapping the full run reported one failure in [multi-model routing](../../../../nuo-server/tests/e2e/schedules/app/multi_model.rs). Both routes declined before dispatch in the expensive-primary case. The business checks passed. The routing test passed in the full run and ten consecutive isolated reruns. Running the three-suite command again on its own passed all 229 checks. The cause of the first failure remains unconfirmed.

The runs include local uncommitted sources. Recorded commits and dependency metadata match P4-E. The reports are build artifacts and need regeneration after cleanup.

## Usage boundaries

This example assumes a trusted local owner, executables and private storage. Drafts and simulated orders are stored in plaintext. The file checks cannot protect against a process with control of that directory. The owner program ships separately from the guest and has no production purchasing connector. No remote CI, live provider billing or real transactions were exercised. The Linux result provides L3 evidence only.

## Next steps

P4-G can target long-running tasks (`autonomy`) with an installed workflow that resumes a durable wait after restart. Check that settled work and charges survive, and that expired or revoked decisions cannot resume execution.

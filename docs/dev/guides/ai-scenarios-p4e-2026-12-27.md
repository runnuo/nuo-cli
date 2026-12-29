# AI Scenarios P4-E · Automated Workflow Acceptance

2026-12-27 17:15:29 (SGT) · Linux x86_64 · [Previous round](ai-scenarios-p4d-2026-12-27.md) · [Next round](ai-scenarios-p4f-2026-12-27.md)

**Automated workflows (`workflow`) advanced from L2 to L3.** All 260 checks and 23 minimum level requirements passed. The 244 P4-D checks still pass. This round adds 3 runtime checks, 3 guest decision checks and 10 standalone plugin process checks to the catalog. Across 25 scenarios, 18 reached L3 and 7 reached L2.

[Markdown report](../../../../nuo-lib/target/conformance/p4e-20261227T091346Z/report.md) · [JSON report](../../../../nuo-lib/target/conformance/p4e-20261227T091346Z/report.json) · [Install Reorder Desk](../../../../nuo-lib/examples/workflow/README.md) · [Server rules](../../../../nuo-server/docs/how-to/apps.md)

## What the workflow decides

The [standalone package](../../../../nuo-lib/examples/workflow/plugin.toml) provides four roles, a native read-only inventory tool and an ABI 4 WASM workflow. Each process test installs the package in a fresh instance. The owner activates its members, approves the stock reader and grants the counter the exact delegated lookup. The extension digest identifies the package for activation. The workflow has its own digest for interactive grants and scheduled execution.

The [guest](../../../../nuo-lib/crates/nuo-app-sdk/examples/reorder_plan.rs) reads stock for `A1` and validates the role, tool name, outcome and structured artifact. The tool's display text omits the quantity. The guest recomputes the shortfall from the receipt and keeps model text out of subsequent prompts.

- With 17 units available and a target of 15, no child inference is needed.
- With a target of 20, the planner must propose exactly `reorder 3`. The reviewer must reply `approved`. The successful recommendation is `A1: reorder 3 units`.
- [Guest tests](../../../../nuo-lib/crates/nuo-app-sdk/tests/reorder_plan.rs) exercise invalid settings, malformed receipts, additional instructions, wrong quantities, mismatched roles, extra replies and exhausted task budgets. Failure preserves the prior guest state.

## Regressions and fixes

The [interactive budget test](../../../../nuo-server/src/workflows/tests.rs) reproduced a direct tool call accepting an explicit null task limit. The [tool](../../../../nuo-server/src/workflows/tool.rs) now applies defaults only when inputs are absent. It rejects 17 invalid task and timeout inputs before loading the workflow or checking its roles. The legal endpoints of 1–16 tasks and 10–600 seconds remain valid.

The old server binary failed 3 of the 10 process tests. It still sent the proposal for review after a workflow grant was withdrawn or its logical name became ambiguous. When the grant was withdrawn during review it published the successful recommendation. The new binary passed all ten tests in three consecutive runs.

The [session executor](../../../../nuo-server/src/composition/workflow_tool.rs) checks the live grant at preflight and after acquiring a child slot for a task or tool. For an exact pin it checks the installed digest. For a name it checks that a fresh inventory still resolves uniquely to that digest. The [runner](../../../../nuo-server/src/workflows/runner.rs) also checks before a human question or commit. The [registry](../../../../nuo-server/src/hosting/registry/scheduled.rs) discards a refresh if the configured grant list changed while the inventory was loading.

## Process evidence

The [interactive tests](../../../../nuo-server/tests/e2e/schedules/workflow/interactive.rs) use the actual CLI tool result and provider messages. For changes during a run the test holds a model response until installation or revocation has taken effect. The [scheduled tests](../../../../nuo-server/tests/e2e/schedules/workflow/scheduled.rs) inspect the owner's persisted ledger and compare it with observed model calls.

| Check | Observed outcome |
| --- | --- |
| Installed workflow | The shortfall triggers exactly two child requests. Sufficient stock skips both. |
| Missing delegation | An unavailable stock lookup stops before planning. |
| Task budget | A zero cap is refused. A cap of one permits planning but prevents review. |
| Reviewer revoked | No proposal reaches the revoked role. |
| Workflow withdrawn during planning | The active run cannot dispatch its next step. |
| Workflow withdrawn during review | The final result cannot publish a successful recommendation. |
| Second revision installed | A name grant becomes ambiguous. Pinning the original digest admits only that revision. |
| Funded schedule | One tool call and two model tasks settle. The committed state records 17 available, target 20 and a shortfall of 3. |
| Exhausted funds | A 14 nano-USD test budget is spent on planning. Review never starts and the inventory state stays unset. |
| Wrong state version | Version 2 against the installed version 1 fails before lookup, inference or charges. |

The synthetic provider reports five input tokens and one output token per task. The fixture prices them at 2 and 4 nano-USD per token respectively. The funded test permits exactly 28 nano-USD. These values exercise accounting only.

## Rerunning and development baseline

The [catalog](../../../../nuo-lib/conformance/catalog.json) requires 5 contract checks, 13 runtime checks and 13 reference checks in one run. [Server CI](../../../../nuo-server/.github/workflows/ci.yml) now requires `workflow=L3`. [Level tests](../../../../nuo-lib/conformance/test_conformance.py) cover missing suites and individual failed, skipped or missing checks.

```sh
cd "$RUNNUO_WORKSPACE/nuo-lib"
python3 -B -m unittest discover -s conformance
python3 -B -m conformance --suite contracts --suite protocol --suite agent --suite server --require workflow=L3
```

The [full run](../../../../nuo-lib/conformance/README.md#verified-workspace-combination) includes both clients. Desktop used the [temporary P3-I configuration](ai-scenarios-p3i-2026-12-27.md#rerunning-and-development-baseline) with the locked Optics 0.0.128 sources (`f455935c`) and matching native build because the adjacent checkout is 0.0.129. The workspace configuration, lockfiles and Netune pins were preserved.

| Workspace | Baseline | Unit | Integration | Process |
| --- | --- | ---: | ---: | ---: |
| nuo-lib | `7e191d88` | 1062 | 35 | — |
| nuo-agent | `182cd969` | 539 | 3 | — |
| nuo-server | `8133f8cb` | 1269 | 12 | 53 |
| nuo-cli | `a761bdd9` | 2414 | 1 | 7 |
| nuo-desktop | `828090f0` | 118 | 1 | 2 |

Regular nextest profiles passed 5,516 tests with some overlap with scenario checks. All 30 Python acceptance tests and 14 wire smoke checks passed. Formatting, architecture checks, all-target compilation and Clippy with warnings denied passed across five workspaces. The CLI build without default features passed with unused dependency warnings for `fastrand` and `toml`. Windows MSVC and macOS x86_64 test compilation passed for `nuo-protocol` and `nuo-host`. Offline `cargo deny` passed in the shared library with an unused `BSL-1.0` allowance.

The runs include local uncommitted sources. Recorded commits and dependency metadata match P4-D. The reports are build artifacts and need regeneration after cleanup.

## Usage boundaries

These Linux tests exercise real local processes with synthetic inventory and a loopback model. The native stdio tool runs as the host user. Withdrawing an interactive grant cannot recall prompts already sent or disable a separately configured schedule. The workflow recommends a quantity without writing to a business system. No remote CI, live provider billing or production transaction was tested. No L4 claim is made.

## Next steps

P4-F can target `business` with a simulated order system. Verify that approval binds the exact operation, retries cannot duplicate writes and an interrupted operation can be reconciled before any further attempt.

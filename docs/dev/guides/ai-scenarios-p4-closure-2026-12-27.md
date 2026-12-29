# AI Scenarios · P4 Local Acceptance Summary

2026-12-27 19:03:23 (SGT) · Linux x86_64 · [P2 handoff](ai-scenarios-p2-handoff-2026-12-26.md) · [P4-I baseline](ai-scenarios-p4i-2026-12-27.md)

**All 25 catalog scenarios reached L3 in one run.** All 349 checks passed, including every one of the 330 P4-I checks. The three remaining L2 scenarios advanced together. The catalog now has no missing or unmet checks through L3. This closes the local acceptance goal for this version of the catalog.

[Markdown report](../../../../nuo-lib/target/conformance/p4close-20261227T105802Z/report.md) · [Machine-readable evidence](../../../../nuo-lib/target/conformance/p4close-20261227T105802Z/report.json) · [Acceptance rules](../../../../nuo-lib/conformance/README.md#reading-the-report) · [Draft workflow](../../../../nuo-lib/examples/human-review/README.md)

## One installed workflow, two clients

The [process test](../../../../nuo-server/tests/e2e/schedules/app/clients.rs) installs a standalone ABI 4 package in a disposable instance and drives the daemon with the CLI. Setup acquires the `explore` grant without running inference. A manual trigger obtains one synthetic draft from a loopback provider. A local owner previews `Keep` and confirms it. The test observes one attempt, one task, one model request after seeding and one history item. A changed setup, wrong wait ID, changed selection and reused confirmations fail. Reading the final report leaves usage and history intact.

| Scenario | Contract | Runtime | Installed | Same-run client evidence |
| --- | ---: | ---: | ---: | --- |
| `review` | 5 | 3 | 3 | Both clients show the missing parent and the ready plan. A valid preview must match the inputs, readiness and approval window. An applied receipt cannot reopen confirmation. |
| `answer-review` | 2 | 6 | 3 | The current question, exact label, cost warning and confirmation phase travel together. A closed wait offers no answer or cancellation. Desktop also checks local ownership and the pending revision. |
| `declarative-view` | 1 | 2 | 3 | The terminal and headless Desktop display `Draft retained` at two widths each. An unknown node uses the fallback. Rendering the report sends no actions. |

The three rows share one installation check, counted once in the overall total. The [runner](../../../../nuo-lib/conformance/runner.py) gives CLI and Desktop independent copies of the same temporary setup, answer and view captures. The server supplies the actual missing-parent, ready and applied reviews. Compatibility and rejection tests also use shared vectors and deliberately modified copies. Legacy hosts and stale replies are simulated. The workflow test uses the real CLI and server. Desktop replays the replies through its state machine and renderer without a native window.

### Review a draft as its local owner

Follow the [draft installation and setup instructions](../../../../nuo-lib/examples/human-review/README.md#local-owner-operations) first. The live example may incur model charges. Once the plan is waiting, use one client to answer.

In the [CLI](../../reference/commands.md#waiting-for-an-owner-response), replace `WAIT_ID` with the current question ID and `REVIEW_ID` with the token from the preview. Confirm only after checking the draft, ID and choice.

```sh
nuo action --manage draft
nuo action --manage draft answer --set wait=WAIT_ID --set choice=Keep
nuo action --manage draft answer --set wait=WAIT_ID --set choice=Keep --apply REVIEW_ID
nuo action draft report
```

In [Desktop](../../../../nuo-desktop/README.md) Client mode over local IPC, open **Plugins → Workflows → Manage** for `draft`. Review the answer corresponding to `Keep`. Check the ID and label before choosing **Confirm answer**. After a lost reply, inspect the plan again. The [shared checks](../../../../nuo-lib/docs/reference/durable-workflows.md#checking-replies-in-clients) prevent an expired or mismatched preview from authorizing a new request.

## Regression evidence

Before the client changes, a closed question still offered CLI commands and could start a Desktop reply. An unsolicited setup preview could also reopen the Desktop confirmation control. Regression tests reproduced all three. The clients now check reply phase and deadlines. Desktop ties the response to the pending setup and clears that pending request once handled.

The [earlier full run](ai-scenarios-p4i-2026-12-27.md#first-run-and-retests) also exposed three intermittent failures. Two focused tests reproduced conditions that could explain the symptoms. The earlier logs cannot establish every cause.

| Observation | Check and outcome |
| --- | --- |
| Scheduled parent missing immediately before startup repair | [Resume lookup](../../../../nuo-server/crates/nuo-persistence/src/thread/catalog.rs) repairs the requested journal on a catalog miss, then reads a fresh snapshot. Tests cover deleted, unknown and mismatched journals and retain indexed legacy IDs. |
| Primary model route declined before dispatch | [Reloading an unchanged user provider](../../../../nuo-server/crates/nuo-model-routing/src/routing/tests/routes.rs) during credential binding used to invalidate the route. Identical declarations now preserve identity. Changes to the endpoint or credential source, removal and reinstallation invalidate the old binding. |
| Setup rejected an approval on time grounds | [The approval check](../../../../nuo-lib/crates/nuo-protocol/src/workflow/effect.rs) distinguishes a clock reading before issuance from expiry. A persisted approval rejects both conditions without being consumed. The earlier log lacked timestamps to distinguish them. |

## Reproduce the decision

Run from the shared workspace with [aligned sibling dependencies](../../../../nuo-lib/conformance/README.md#verified-workspace-combination). Both reports are local build artifacts. Regenerate them after cleaning `target`.

```sh
cd "$RUNNUO_WORKSPACE/nuo-lib"
rustup target add wasm32-unknown-unknown
python3 -B -m unittest discover -s conformance
python3 -B -m conformance --all --require-all L3
```

`--require-all L3` covers every scenario, including future catalog additions. Every registered check must pass in the same run with retries disabled. The [client command](../../../../nuo-lib/conformance/README.md#workflow-reviews-and-report-display) selects five of the seven suites. Omitting `installed` leaves all three client scenarios at L2. The [shared workflow](../../../../nuo-lib/.github/workflows/ci.yml) gates their contracts at L1 and the [Desktop workflow](../../../../nuo-desktop/.github/workflows/ci.yml) requires L3.

| Workspace | Baseline | Unit | Integration | Process |
| --- | --- | ---: | ---: | ---: |
| nuo-lib | `7e191d88` | 1068 | 52 | — |
| nuo-agent | `182cd969` | 540 | 3 | — |
| nuo-server | `8133f8cb` | 1286 | 12 | 53 |
| nuo-cli | `a761bdd9` | 2415 | 1 | 7 |
| nuo-desktop | `828090f0` | 120 | 1 | 2 |

The regular nextest profiles passed 5,560 tests, some of which also count as scenario checks. All 49 Python tests and 14 Wire smoke checks passed. CLI and Desktop separately connected to private daemons over local IPC and authenticated WebSocket. Those transport tests do not drive Desktop through the installed draft. Formatting, architecture checks, all-target compilation and Clippy with warnings denied passed in all five workspaces. Shared protocol and host tests compiled for Windows MSVC and macOS x86_64. The CLI check without default features retained unused `fastrand` and `toml` warnings. Offline `cargo deny` passed with an unused `BSL-1.0` allowance.

While the persistence and server changes were underway, a setup build read different versions of the two crates and failed before running a test. After rebuilding, the installed draft and event tests passed together. All three previously intermittent process tests also passed three consecutive iterations each with retries disabled. The separate client run passed 129 checks before the additional recovery and timing checks were registered. Only the complete run above determines the reported levels.

## Scope of the result

The five development workspaces include uncommitted files and path patches. Baseline commits and lock metadata match P4-I. As in [P3-I](ai-scenarios-p3i-2026-12-27.md#rerunning-and-development-baseline), Desktop used a temporary Cargo configuration for locked Optics 0.0.128 (`f455935c`) because the adjacent checkout was 0.0.129. The committed `nuo-lib` pin (`v0.0.2` at `c9d625e`) predates `SetupReview`. Release verification needs aligned shared dependencies and lockfiles. No release checkout, pin or remote CI run was used to establish the result.

L3 is the highest level this runner awards. It covers the listed synthetic cases on Linux x86_64. Production acceptance would require pinned platform, plugin and model versions, representative evaluation data, agreed quality, latency and cost limits, repeated measurements, load and recovery tests, and retained failure samples. Native Desktop interaction and real provider quality remain unmeasured.

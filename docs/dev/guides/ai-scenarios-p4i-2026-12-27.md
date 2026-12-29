# AI Scenarios P4-I · Local Document Retrieval Acceptance

2026-12-27 18:31:25 (SGT) · Linux x86_64 · [Previous round](ai-scenarios-p4h-2026-12-27.md)

**Local document retrieval (`local-search`) advanced from L2 to L3.** All 330 checks and 25 minimum level requirements passed. The 311 P4-H checks still pass. Across 25 scenarios, 22 reached L3 and 3 reached L2.

[Markdown report](../../../../nuo-lib/target/conformance/p4i-20261227T102825Z/report.md) · [JSON report](../../../../nuo-lib/target/conformance/p4i-20261227T102825Z/report.json) · [Install Reference Desk](../../../../nuo-lib/examples/local-search/README.md) · [Server role setup](../../../../nuo-server/docs/how-to/role-plugins.md#4-automatic-retrieval)

## What the model receives

The [researcher role](../../../../nuo-lib/examples/local-search/agents/researcher/agent.toml) issues a visible question to two separately approved readers. The [bilingual handbook](../../../../nuo-lib/crates/nuo-tool-sdk/examples/handbook_search/sections.rs) supplies a checklist and the [glossary](../../../../nuo-lib/crates/nuo-tool-sdk/examples/policy_glossary.rs) supplies a definition. A third source, `knowledge:manual`, searches documents granted to the role or session through the [host data interface](../../../../nuo-lib/docs/reference/host-data.md#documents-and-evidence). The two native tools do not need access to this collection.

For `refund` or `退款`, a manual run with a real daemon and CLI recorded the following evidence in five requests to a loopback model. The host supplies the installed tool IDs and the document revision.

| Change before the question | Citations in model input |
| --- | --- |
| Owner-only document | `handbook/v1#refund` and `glossary/v1#refund` |
| Grant document to the installed researcher | Both public sources and `knowledge reference-example@<revision>#1 · manual/refund.md` |
| Revoke the document grant | Both public sources, with no private text or revision |
| Revoke the glossary tool | Handbook only |
| Approve the glossary again | Both public sources |

The [six process tests](../../../../nuo-server/tests/e2e/data_plugins/local_search.rs) also inspect successive turns in the same resumed session. A [test-only reader](../../../../nuo-server/tests/e2e/data_plugins/local_search/reader.py) records actual query arguments in a disposable instance. It simulates a stalled process, a broken response frame, a successful array with an invalid passage and a failed result carrying plausible text. In each case the completed handbook and authorized manual passages retain their exact citations. The next healthy turn contains all three sources. The original example has no fault modes.

## Regressions and fixes

Six focused tests failed before the changes and passed afterwards.

- The [Agent](../../../../nuo-agent/crates/nuo-agent/src/agent/state.rs) now applies the user's persisted tool settings and temporary hook disables to automatic reads. [Agent tests](../../../../nuo-agent/crates/nuo-agent/src/agent/tests.rs) cover aliases and restoration. [Server assembly](../../../../nuo-server/src/composition/bootstrap/tests.rs) also checks an installed reader alongside role memory.
- The [plugin host](../../../../nuo-server/crates/nuo-plugin-host/src/tool.rs) rejects conflicting scopes and malformed package permissions for automatic readers. After a process exits, a [new handshake](../../../../nuo-server/crates/nuo-plugin-host/src/tool/tests.rs) must still qualify every previously mounted reader in that package before the next request is sent.
- The [collector](../../../../nuo-server/src/composition/retrieval.rs) checks the shared deadline before starting a source and before accepting its results. A response ready exactly at the deadline used to displace a completed citation when `top_k = 1`. The two timing tests use a paused clock. Both timing tests and the reader restart test also passed 25 consecutive iterations each.
- The [shared merger](../../../../nuo-lib/crates/nuo-protocol/src/knowledge.rs) now pairs batches with their source names before excluding empty batches from the budget calculation. An unavailable source can no longer cause the only completed excerpt to be shortened.

## Rerunning and development baseline

The [catalog](../../../../nuo-lib/conformance/catalog.json) adds 19 checks. The scenario uses two contract checks, twelve runtime checks and nine reference checks, including [three SDK checks](../../../../nuo-lib/crates/nuo-tool-sdk/tests/handbook_search.rs). [Shared CI](../../../../nuo-lib/.github/workflows/ci.yml) requires L1 and [Server CI](../../../../nuo-server/.github/workflows/ci.yml) requires L3. The [level tests](../../../../nuo-lib/conformance/test_conformance.py) also verify that omitting Agent checks caps the result at L1 and missing a reference test caps it at L2.

```sh
cd "$RUNNUO_WORKSPACE/nuo-lib"
python3 -B -m unittest discover -s conformance
python3 -B -m conformance --suite protocol --suite agent --suite server --require local-search=L3
```

The [full run](../../../../nuo-lib/conformance/README.md#verified-workspace-combination) covered both clients and all six suites. As in [P3-I](ai-scenarios-p3i-2026-12-27.md#rerunning-and-development-baseline), Desktop used a temporary configuration pointing at the locked Optics 0.0.128 sources (`f455935c`) and matching native build because the adjacent checkout was 0.0.129. The workspaces include uncommitted changes. Recorded commits and dependency metadata match P4-H. The reports are local build artifacts.

| Workspace | Baseline | Unit | Integration | Process |
| --- | --- | ---: | ---: | ---: |
| nuo-lib | `7e191d88` | 1064 | 52 | — |
| nuo-agent | `182cd969` | 540 | 3 | — |
| nuo-server | `8133f8cb` | 1281 | 12 | 53 |
| nuo-cli | `a761bdd9` | 2414 | 1 | 7 |
| nuo-desktop | `828090f0` | 118 | 1 | 2 |

Regular nextest profiles passed 5,548 tests, with some overlap with scenario checks. All 42 Python tests and 14 Wire smoke checks passed. Formatting, architecture checks, all-target compilation and Clippy with warnings denied passed in all five workspaces. Windows MSVC and macOS x86_64 compilation passed for shared protocol and host tests, both reader examples and the handbook tests. The CLI check without default features reported unused `fastrand` and `toml` dependencies. Offline `cargo deny` passed with an unused `BSL-1.0` allowance.

## First run and retests

An [earlier full run](../../../../nuo-lib/target/conformance/p4i-20261227T102447Z/report.md) used `TMPDIR=/var/tmp`. All local search checks passed, but three pre-existing checks in other scenarios failed.

| Check | Observation |
| --- | --- |
| `multi-model-live` | The primary route declined before dispatch. The test timed out waiting for a request at the first provider. The log did not identify the reason for the decline. |
| `events` | The scheduler reported a missing durable session. The daemon logged a repair of that session's index about 21 ms later. |
| `research-conflict` | Setup rejected the approval during its timestamp check. The conflict assertion was never reached. |

All three passed on three targeted reruns each, including a rerun with `/var/tmp`. The complete rerun used the default temporary directory as in P4-H. No test assertions, timeouts or scheduler behavior were changed between these runs. The reported levels come exclusively from the complete rerun. The passing reruns do not establish the cause of the transient failures.

## Usage boundaries

The 1,500 ms deadline applies to source collection. Rendering and model inference take additional time. Valid results still share a six-item cap and a 1,536-token estimate. The host may shorten an excerpt and mark it as truncated. An incomplete reader batch contributes nothing. The scenario verifies what reaches the model. Answer accuracy and corpus quality require separate evaluation.

Approved native readers run under the host account and receive the visible question. Review each binary before approval. Revocation affects future reads and cannot erase prior model requests or quoted answers. Only local fixtures and simulated model responses were used. Remote CI and production deployment were outside this run.

## Follow-up

The [P4 acceptance summary](ai-scenarios-p4-closure-2026-12-27.md) covers the three remaining client scenarios together and revisits the intermittent failures recorded above.

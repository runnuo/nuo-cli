# AI Scenarios P4-C · Deep Research Acceptance

2026-12-27 16:39:20 (SGT) · Linux x86_64 · [Previous round](ai-scenarios-p4b-2026-12-27.md) · [Next round on multi-agent collaboration](ai-scenarios-p4d-2026-12-27.md)

**Deep research `research` advanced from L2 to L3.** This round passed all 235 checks and 21 minimum level requirements. All 227 results from P4-B remained passing, with 2 new historical-evidence regression checks and 6 standalone plugin process tests added. Across 25 scenarios, 16 reached L3 and 9 reached L2.

[Markdown report](../../../../nuo-lib/target/conformance/p4c-20261227T083751Z/report.md) · [JSON report](../../../../nuo-lib/target/conformance/p4c-20261227T083751Z/report.json) · [Walkthrough example](../../../../nuo-lib/examples/research/README.md) · [Host historical verification rules](../../../../nuo-server/docs/how-to/apps.md#check-the-original-evidence-cycle)

## Inspecting Research Results

The [standalone plugin `source-review`](../../../../nuo-lib/examples/research/plugin.toml) provides `investigator`, `reader`, and `reviewer` roles alongside an ABI 2 workflow. After activating members per the [installation guide](../../../../nuo-lib/examples/research/README.md#install-the-research-packages), you can try two paths independently:

- **Compare supplied materials.** The [investigation team](../../../../nuo-lib/examples/research/README.md#compare-two-conflicting-descriptions) analyzes an announcement and a migration guide in parallel. The migration guide explicitly corrects the default format version without explaining why the deprecation month differs. Run `nuo-server schedule show research` to inspect `team.board`, confirming the default format is `resolved` and the deprecation month is `disputed`. This path fetches no web pages.
- **Verify quotations.** The [source-audit workflow](../../../../nuo-lib/crates/nuo-app-sdk/examples/source_audit.rs) first compares target URLs, host receipts, and verbatim quotes across two reads, then asks the reviewer to confirm. The workflow emits `verified` only when both texts match and the reviewer confirms verbatim. When both quotes exist verbatim in their sources yet disagree in content, both records are preserved and marked `conflict`.

After finishing [workflow setup](../../../../nuo-lib/examples/research/README.md#verify-both-primary-sources), trigger one cycle at a time manually. Inspect the report after settlement, specifying the exact cycle range when exporting:

```sh
nuo action audit run r1
nuo action --manage audit --json
nuo action audit report
nuo action --history audit --key default-format
nuo action --export audit --format json --from 1 --to 1 --verified-only
```

The final command fails if no findings in the export range qualify. When reading history, distinguish report cycle `cycle`, evidence cycle `evidence_cycle`, and read timestamp `observed_at`: a Cycle 2 report may carry forward a quotation verified in Cycle 1.

## Fixes and Scope

[Host attestation logic](../../../../nuo-server/src/workflows/attestation.rs) previously looked up URLs, digests, and quotes individually, which failed to prove that a historical record supported the whole finding being committed. Both [regression tests](../../../../nuo-server/src/schedules/app/tests.rs) failed before the fix and passed afterward.

1. A historical `verified` finding must originate from the exact same committed verification result. Carrying it forward requires `deferred = true` and `changed = false`, preserving the original evidence cycle, key, value, reason, visibility, and complete ordered evidence. Old findings cannot be rewritten as new changes, conflicts cannot be upgraded to verified, multiple receipts cannot be spliced together, and previously restricted evidence cannot be made public.
2. Recent reports may retain only a subset of an older cycle's findings. The host now fetches missing findings on demand and merges archived reads from that same cycle, instead of skipping the entire cycle merely because another finding already appears in recent records.

The example also applies its own reuse rule. Changing the research question, URLs, or publishers forces re-investigation; the changed-question test reproduced stale-answer reuse prior to binding the question. Now the workflow only attempts direct re-read digest comparison when the prior cycle was verified and both pieces of evidence are under 300 seconds old at cycle start. If neither digest changed, it may reuse once without calling a model. Both the age threshold and reuse cap are governed by the example workflow.

## Six Process Acceptance Tests

Both the [team test](../../../../nuo-server/tests/e2e/schedules/research.rs) and the [citation test](../../../../nuo-server/tests/e2e/schedules/research/audit.rs) start from empty instances and install the built standalone package via owner commands.

| Check | Verified outcome |
| --- | --- |
| Parallel investigation | Holds one initial reply while the other settles durably; review starts only after both finish. Accepted inbox items omit the unresolved deprecation date. |
| Reads and restart | Cycle 1 verifies both quotes; after restart, Cycle 2 carries forward the original receipts and timestamps, and Cycle 3 reads the updated version. Exporting verified-only findings returns all three cycles. |
| Changed question | Pauses, updates the question, and resumes via owner commands. Re-invokes both readers and the reviewer even though pages are unchanged. |
| Stale quotation | Pages update while the model repeats the prior cycle's quote. The stale answer is excluded from new findings and from that cycle's verified export. |
| Source conflict | Both quotes verify against their primary texts yet contradict each other. Disagreement is preserved with no verified finding. |
| Reject ungrounded answers | Independently simulates skipping the read tool, mismatched URLs, and a reviewer altering a quote; all three are rejected. |

The [conformance catalog](../../../../nuo-lib/conformance/catalog.json) requires 2 contract, 8 runtime, and 6 standalone plugin checks passing in the same run. [Missing-evidence tests](../../../../nuo-lib/conformance/test_conformance.py) confirm L3 is withheld if any standalone plugin test fails or is missing. Because scheduled monitoring reuses team investigation and citation attestation capabilities, its check count rose from 12 to 14 while remaining at L3.

## Rerunning and development baseline

[Server CI](../../../../nuo-server/.github/workflows/ci.yml) added `research=L3`. Standalone reruns passed all 56 protocol and 129 server checks. Existing citation, mirror, and truncation regressions were also run against the local Scout plugin.

```sh
cd "$RUNNUO_WORKSPACE/nuo-lib"
python3 -B -m unittest discover -s conformance
python3 -B -m conformance --suite protocol --suite server --require research=L3
```

See the [conformance guide](../../../../nuo-lib/conformance/README.md#verified-workspace-combination) for the full-combination command. Sibling Optics is at 0.0.129 while Desktop pins 0.0.128; this round reused the [temporary config from P3-I](ai-scenarios-p3i-2026-12-27.md#rerunning-and-development-baseline), bind-mounting a config copy pointing to `v0.0.128` (`f455935c`) sources and native build outputs solely for Desktop Cargo processes. Original workspace configs, lock files, and Netune pins were untouched.

| Workspace | Baseline | Unit | Integration | Process |
| --- | --- | ---: | ---: | ---: |
| nuo-lib | `7e191d88` | 1062 | 32 | — |
| nuo-agent | `182cd969` | 536 | 3 | — |
| nuo-server | `8133f8cb` | 1267 | 12 | 53 |
| nuo-cli | `a761bdd9` | 2414 | 1 | 7 |
| nuo-desktop | `828090f0` | 118 | 1 | 2 |

Standard nextest suites across all five repositories passed 5,508 tests in total, overlapping with scenario conformance. Also passed: 28 Python conformance tests, 14 Wire smoke checks, formatting and architecture checks across all five repositories, all-target compilation, Clippy (warnings as errors), CLI build check with default features disabled, and cross-compilation checks of `nuo-protocol` and `nuo-host` tests on Windows MSVC and macOS x86_64. Shared-library offline `cargo deny` passed, noting unused `BSL-1.0` in the license allowlist. Disabling default CLI features noted unused `fastrand` and `toml` dependencies.

Commit hashes mark development baselines only; conformance included local uncommitted sources. Reports live in the build directory and must be regenerated after cleaning. Five-repository baselines and dependency info match P4-B.

## Usage Boundaries

This round ran local Linux x86_64 verification only. The real host executes WASM workflows and invokes an [offline reader tool](../../../../nuo-server/tests/e2e/schedules/reader.rs), using deterministic test data for models and articles. Actual network access is governed by the web tool and its configuration. Publisher labels are supplied by the owner; verifying a quote does not prove source independence or factual accuracy. Remote CI, live public-web research, and commercial model quality evaluations were not run; L4 is not granted.

## Next Steps

P4-D should advance multi-agent collaboration `collaboration`, focusing on how standalone specialized roles enforce least privilege, isolate visible information between roles, and intercept tasks whose permissions are revoked while queued before dispatch.

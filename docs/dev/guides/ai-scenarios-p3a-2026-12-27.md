# AI Scenarios P3-A · Standalone Plugin Acceptance

2026-12-27 00:15:26 (SGT) · Linux x86_64 · [P2 Handoff](ai-scenarios-p2-handoff-2026-12-26.md)

For subsequent progress, see [P3-B Coding Assistant Acceptance](ai-scenarios-p3b-2026-12-27.md). The sections below preserve the P3-A results from that point in time.

**Knowledge base, long-term memory, and large-file analysis all advanced from L2 to L3.** All 98 checks and 12 minimum level requirements passed in the same run. Across 25 scenarios, 5 are at L3, 12 at L2, and 8 at L0. Stock audit and human review, previously at L3, continued to pass.

[Markdown report](../../../../nuo-lib/target/conformance/p3a-20261226T161437Z/report.md) · [JSON report](../../../../nuo-lib/target/conformance/p3a-20261226T161437Z/report.json) · [Scenario catalog and grading rules](../../../../nuo-lib/conformance/README.md)

## Newly Added Installable Examples

Each example's README includes installation, authorization, and standalone test commands. Tests start from a temporary instance with no preinstalled test roles, inspect, install, and activate extensions via `nuo-server plugin`, and approve native tools. After a daemon restart, the real CLI starts a new session with the installed role, while a loopback model records actual requests.

| Scenario and install guide | Verified behavior | End-to-end test |
| --- | --- | --- |
| [Knowledge base `policy-desk`](../../../../nuo-lib/examples/rag/README.md) | Public terms carry independent provenance. Private manual contents, revisions, and sources appear only after granting access to the runtime role. Granting to a logical role of the same name has no effect; public terms remain searchable after revocation or deletion. | [rag.rs](../../../../nuo-server/tests/e2e/data_plugins/rag.rs) |
| [Long-term memory `project-notes`](../../../../nuo-lib/examples/long-memory/README.md) | Declarative-only role persists memory per project. After restart, citations and profile sources verify in the same project, while another project cannot recall or delete the record. Also tests role validation, confirmation, export, expiration, clearing, and restart. | [memory.rs](../../../../nuo-server/tests/e2e/data_plugins/memory.rs) |
| [Large-file analysis `column-analysis`](../../../../nuo-lib/examples/analysis/README.md) | Uploads 4,370,000 bytes and verifies SHA-256. The loopback model extracts 460,000 rows and sum 690,000 from the authorized full summary, invoking the native tool to compute the exact mean `3/2`. No new summaries or tool results appear after revocation or deletion. | [analysis.rs](../../../../nuo-server/tests/e2e/data_plugins/analysis.rs) |

### Two IDs Plugin Authors Should Keep Straight

Use logical names inside role manifests, such as `policy-glossary/lookup_policy_term`. This round fixed the [extension linker](../../../../nuo-server/crates/nuo-plugin-host/src/lifecycle/extension/link.rs) so activation resolves retrieval producer package names from validated tool dependencies, matching the runtime IDs used by tool bindings. Built-in `knowledge:manual`, `memory`, and `artifacts` keep their original names.

Use installed role IDs for role selection, data grants, and memory management. Inspect `entries[].origin` via `nuo-server plugin list --json` to match the extension, revision, and member, then read the corresponding `id`. Re-verify readers and memory scopes after switching revisions. See the [host data interface](../../../../nuo-lib/docs/reference/host-data.md).

## Rerunning

Run from the [five-repository development checkouts](ai-scenarios-p2-handoff-2026-12-26.md), preserving local path dependencies, lock files, and Netune pins. Ensure Python 3.11+, each repository's required Rust toolchain, cargo-nextest, the `wasm32-unknown-unknown` target, and Desktop native dependencies are ready. Reports live in the local build directory and can be regenerated after cleaning with the commands below.

```sh
cd "$RUNNUO_WORKSPACE/nuo-lib"
python3 -B -m unittest discover -s conformance
cargo test --locked -p nuo-tool-sdk --features plugin-runtime --examples
python3 -B -m conformance --all \
  --require stock-audit=L3 --require conversation=L2 --require monitoring=L2 \
  --require review=L2 --require declarative-view=L2 --require answer-review=L2 \
  --require human-review=L3 --require autonomy=L2 --require business=L2 \
  --require rag=L3 --require long-memory=L3 --require analysis=L3 \
  --output "target/conformance/p3a-$(date -u +%Y%m%dT%H%M%SZ)"
```

The runner matches tests individually; if a standalone plugin test is missing, fails, or is skipped, the corresponding scenario caps at L2. Because standalone Server CI lacks parts of the CLI and Desktop prerequisite evidence, only `long-memory` was raised to L3 there. L3 for `rag` and `analysis` requires the full combination.

### Local Environment and Verified Scope

All five repositories ran from development workspaces with uncommitted changes; commit hashes below identify baselines only. Server, CLI, and Desktop are on `local`; `nuo-lib` and `nuo-agent` are on single checkouts of `main`. All four consumer repositories resolve sibling `nuo-protocol 0.0.2`, and Server and Desktop use sibling `nuo-agent 0.0.2`. Netune is `0.2.1` at `9be5585d`. Full commits, lock-file digests, and dependency origins appear under `workspaces` in the JSON report.

| Workspace | Baseline | Unit | Integration | Process |
| --- | --- | ---: | ---: | ---: |
| nuo-lib | `7e191d88` | 1038 | 24 | — |
| nuo-agent | `182cd969` | 528 | 3 | — |
| nuo-server | `8133f8cb` | 1225 | 12 | 53 |
| nuo-cli | `a761bdd9` | 2399 | 1 | 6 |
| nuo-desktop | `828090f0` | 116 | 1 | 2 |

The table counts only tests actually passed in the standard nextest suites; several overlap with scenario acceptance and cannot be summed. All five repositories passed formatting, architecture checks, all-target compilation, Clippy, and diff whitespace checks. All 18 runner tests and 4 native SDK example tests passed. Shared protocol and host test code as well as native tool examples passed cross-compilation checks on Windows MSVC and macOS x86_64.

### Still Unverified

- Process tests ran on Linux x86_64 using a real host and deterministic loopback models. Nothing was executed natively on Windows or macOS, and real model answer quality, argument transcription accuracy, cost, or latency were not evaluated. L4 is not granted.
- Automatic retrieval forwards the user-visible prompt to authorized local retrieval tools. Native binaries execute under the host account, and data grants do not provide OS-level isolation. Revocation and deletion affect only subsequent reads; prior requests and replies may persist.
- Eight L0 scenarios remain. Next round should prioritize `coding`, verifying edit, test, and rollback inside a temporary workspace with a single plugin while confirming out-of-bounds access is denied.

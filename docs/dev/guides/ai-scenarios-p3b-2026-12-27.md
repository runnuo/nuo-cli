# AI Scenarios P3-B · Coding Assistant Acceptance

2026-12-27 00:33:13 (SGT) · Linux x86_64 · [Previous round](ai-scenarios-p3a-2026-12-27.md) · [Next: MCP Ecosystem Acceptance](ai-scenarios-p3c-2026-12-27.md)

**Coding assistant `coding` advanced from L0 to L3.** All 104 checks and 13 minimum level requirements passed. All 98 checks from the previous round were retained, and all other scenario levels remained unchanged. Across 25 scenarios, 6 are at L3, 12 at L2, and 7 at L0.

[Markdown report](../../../../nuo-lib/target/conformance/p3b-20261226T163220Z/report.md) · [JSON report](../../../../nuo-lib/target/conformance/p3b-20261226T163220Z/report.json) · [Installation and walkthrough](../../../../nuo-lib/examples/coding/README.md)

## Verified Behavior

Tests use the single `checked-coding` extension, installing and activating the project-bound `coder` role and the native tool package `wat-editor` in a temporary instance. Configuration pre-authorizes `read_wat` and `checked_edit` only for the example file `math.wat`. A real CLI opens a session, and a loopback model constructs replacement requests from the actual source text and SHA-256 returned by the tool. After writing back, the plugin re-reads the file and compiles and executes the WebAssembly in-process.

| Action | Verified outcome |
| --- | --- |
| Mistakenly change subtraction to multiplication | `add(2, 3)` returns 6 instead of the expected 5. The tool reports a test failure and restores the original file byte-for-byte. Host `/diff` shows nothing pending undo, and `/undo` writes nothing. |
| Fix subtraction to addition | All 8 assertion groups pass, and the file and new digest match. After reconnecting to the same session, `/diff` shows one change and `/undo` restores the original file. |
| File modified externally | On a mid-test conflict, the tool preserves the newer content. After a successful edit followed by a manual edit, the host refuses to overwrite the newer content. |
| Request a file from another project | Both read and write requests are denied by the host; no sentinel token inside the file is leaked, and target bytes remain untouched. |

Fixed the [host change list and undo command](../../../../nuo-server/src/handlers/handlers_slash/commands/workspace.rs). When a completed file edit has identical valid digests before and after the operation, the host retains the log entry while excluding it from pending undoable changes. The latest round is selected before exclusion so an in-round self-rollback never accidentally undoes an earlier round's change. Missing digests cannot prove identical content.

## Evidence and Rerunning

| Level | New checks |
| --- | --- |
| L1 | [11 shared contract inputs](../../../../nuo-lib/crates/nuo-conformance/vectors/code_change.json) verify scope, write classification, read/write conflicts, and undo eligibility. |
| L2 | [Editor integration tests](../../../../nuo-lib/crates/nuo-tool-sdk/tests/checked_edit.rs) verify revisions, match conditions, real execution, and restoration. Host separately tests pre-write logs and undo conflicts. |
| L3 | [Plugin end-to-end tests](../../../../nuo-server/tests/e2e/coding.rs) execute the table above through real install and startup flows, checking undo outcomes via the [session protocol](../../../../nuo-server/tests/e2e/coding/undo.rs). |

`nuo-lib` CI requires `coding=L1`; Server CI and the full combination require `coding=L3`. For standalone reruns, see the [example README](../../../../nuo-lib/examples/coding/README.md). Prepare sibling checkouts, Python 3.11+, Rust, cargo-nextest, the WASM target, and Desktop dependencies per the [conformance environment guide](../../../../nuo-lib/conformance/README.md). Reports live in the local build directory and can be regenerated after cleaning.

```sh
cd "$RUNNUO_WORKSPACE/nuo-lib"
python3 -B -m unittest discover -s conformance
cargo test --locked -p nuo-tool-sdk --test checked_edit
python3 -B -m conformance --all \
  --require stock-audit=L3 --require conversation=L2 --require monitoring=L2 \
  --require review=L2 --require declarative-view=L2 --require answer-review=L2 \
  --require human-review=L3 --require autonomy=L2 --require business=L2 \
  --require rag=L3 --require long-memory=L3 --require analysis=L3 --require coding=L3 \
  --output "target/conformance/p3b-$(date -u +%Y%m%dT%H%M%SZ)"
```

All five repositories used the same development checkouts and uncommitted sources as the previous round; commit hashes identify baselines only. SDK example dev-dependencies added `wasmi 2.0.5`, `wat 1.264.0`, `sha2`, and `tempfile`. Only `nuo-lib/Cargo.lock` changed digest relative to the previous round; Netune pins were untouched. See `workspaces` in the JSON report for exact dependency origins and digests.

| Workspace | Baseline | Unit | Integration | Process |
| --- | --- | ---: | ---: | ---: |
| nuo-lib | `7e191d88` | 1038 | 31 | — |
| nuo-agent | `182cd969` | 528 | 3 | — |
| nuo-server | `8133f8cb` | 1225 | 12 | 53 |
| nuo-cli | `a761bdd9` | 2399 | 1 | 6 |
| nuo-desktop | `828090f0` | 116 | 1 | 2 |

The table reports actual pass counts from standard nextest suites, which overlap with scenario checks. All five repositories passed formatting, architecture checks, all-target compilation, Clippy, and diff whitespace checks. All 19 Python runner tests passed. Offline dependency checks for `nuo-lib` passed, with `cargo deny` noting unused `BSL-1.0` in the allowlist.

## Boundaries and Next Steps

- Scope is limited to a single existing UTF-8 `.wat` file in the workspace root, up to 16 KiB. The interpreter forbids host imports, start functions, tables, and linear memory, and bounds stack and instruction budgets. Arbitrary project builds, general shell access, and real-model fix quality were not verified.
- Single replacements publish via same-directory rename. Concurrent writes can still race between comparison and rename. Check disk state and logs after abnormal process termination. Native plugins execute under the host account; path authorization cannot replace OS isolation.
- Runtime evidence is limited to Linux x86_64. Shared protocol, host, and tool SDK test code plus SDK examples passed Windows MSVC and macOS x86_64 cross-compilation checks. There is no native cross-platform runtime or L4 production evidence.
- Remaining L0 scenarios are `multi-model`, `media`, `voice`, `computer-use`, `mcp`, `application-ui`, and `marketplace`. Next round should prioritize `mcp`, reusing existing reconnect and cancellation checks while adding authorized discovery and change notifications for resources and prompt templates, followed by standalone plugin acceptance.

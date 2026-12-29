# Nuo Plugin and AI Scenario Acceptance · P2 Development Handoff

2026-12-26 · Linux x86_64 · Workspace root `$RUNNUO_WORKSPACE`

See the [P4 local acceptance summary](ai-scenarios-p4-closure-2026-12-27.md) for the current catalog, evidence from both clients and a single command to repeat the complete check.

For subsequent progress, see [P3-A Standalone Plugin Acceptance](ai-scenarios-p3a-2026-12-27.md), [P3-B Coding Assistant Acceptance](ai-scenarios-p3b-2026-12-27.md), [P3-C MCP Ecosystem Acceptance](ai-scenarios-p3c-2026-12-27.md), [P3-D Custom Application UI Acceptance](ai-scenarios-p3d-2026-12-27.md), [P3-E Multi-Model Orchestration Acceptance](ai-scenarios-p3e-2026-12-27.md), [P3-F Image and Video Generation Acceptance](ai-scenarios-p3f-2026-12-27.md), [P3-G Real-Time Voice Acceptance](ai-scenarios-p3g-2026-12-27.md), [P3-H Controlled Computer Use Acceptance](ai-scenarios-p3h-2026-12-27.md), [P3-I Third-Party Plugin Isolation Acceptance](ai-scenarios-p3i-2026-12-27.md), [P4-A Multi-Turn Streaming Conversation Acceptance](ai-scenarios-p4a-2026-12-27.md), [P4-B Scheduled Monitoring Acceptance](ai-scenarios-p4b-2026-12-27.md), [P4-C Deep Research Acceptance](ai-scenarios-p4c-2026-12-27.md), [P4-D Multi-Agent Collaboration Acceptance](ai-scenarios-p4d-2026-12-27.md), [P4-E Automated Workflow Acceptance](ai-scenarios-p4e-2026-12-27.md), [P4-F Enterprise Business Automation Acceptance](ai-scenarios-p4f-2026-12-27.md), [P4-G Long-Running Task Acceptance](ai-scenarios-p4g-2026-12-27.md), [P4-H Event-Driven Task Acceptance](ai-scenarios-p4h-2026-12-27.md), and [P4-I Local Document Retrieval Acceptance](ai-scenarios-p4i-2026-12-27.md). The sections below preserve the P2 results and handoff record from that point in time.

## P2 Local Acceptance Results

The single-run acceptance at 2026-12-26 15:56:14 UTC passed **95 checks and all 12 minimum level requirements**. Across 25 scenarios, 2 reached L3, 15 reached L2, and 8 remained at L0. Sections 1 through 4 below preserve the handoff snapshot to make implementation history and reruns traceable. The workspace builds cleanly again.

[Markdown report](../../../../nuo-lib/target/conformance/p2-20261226T155533Z/report.md) · [JSON report](../../../../nuo-lib/target/conformance/p2-20261226T155533Z/report.json) · [CLI usage](../../reference/commands.md#local-data-management) · [Desktop usage](../../../../nuo-desktop/README.md#knowledge-and-file-analysis) · [Data protocol reference](../../../../nuo-lib/docs/reference/host-data.md)

The reports live locally under `nuo-lib/target/conformance/p2-20261226T155533Z/`. After cleaning build artifacts, rerun using Section 4. Reports were generated from local uncommitted sources and path patches; no release or dependency upgrade was performed.

| Scenario | Level | Same-run evidence |
| --- | --- | --- |
| `rag` | L2 | Five Chinese and five English queries; each language independently achieved 100% Hit@3 and at least 80% P@1. Revisions and provenance are verifiable in real model requests; no new evidence appears when unauthorized, wildcard-denied, revoked, or deleted. |
| `long-memory` | L2 | Cross-session recall, role and project isolation, offline binding, export pagination and frame sizing, synchronous profile removal on source deletion, expiration, capacity eviction, cache invalidation, and restart. |
| `analysis` | L2 | Real CLI transferred 4,500,002 bytes and verified SHA-256, statistics, authorization, revocation, and deletion. The shared layer separately tested interruption, resume, corruption, and expiry cleanup; Desktop process tests verified sandbox isolation. |

### Run Combination and Boundaries

- The five-repository baseline matches the table in Section 1. All four consumer repositories resolve `nuo-protocol 0.0.2` from the sibling `nuo-lib`; Server and Desktop resolve `nuo-agent 0.0.2` from the sibling `nuo-agent`. Server, CLI, and Desktop use Netune `v0.2.1` at `9be5585d`, and Desktop uses local `optics-app 0.0.128`. Desktop builds on Rust 1.95.0; the other repositories use Rust 1.100.0.
- All five repositories passed formatting, architecture checks, all-target compilation checks, Clippy, and diff whitespace checks. Actual pass counts from the standard nextest suites appear in the table below. Filtered-out or ignored tests in each suite are not counted; scenario conformance runs separately by exact test names, so the two counts overlap.
- All 16 Python tests for the conformance runner passed. Real wire fixtures verified local connections for CLI and Desktop as well as authenticated WebSocket behavior. Test code in shared libraries `nuo-protocol` and `nuo-host` passed cross-compilation checks for Windows MSVC and macOS x86_64.
- Native runtime evidence is limited to Linux x86_64. Nothing was run natively on Windows or macOS, and no real commercial models, optional Chinese embedding model weights, or physical displays were used. The fixed lexical benchmark is for regression testing and cannot measure production corpus relevance. All three P2 scenarios still lack standalone plugin end-to-end evidence.
- Desktop management is exposed via the windowless `data` command, and references enter through the chat input box. Standalone mode requires explicitly enabling `retrieval.json` and supports only documents and files. Persistent role memory is provided by Server. WebSocket clients do not have management privileges.
- The next phase can add standalone installed plugin cases for these three scenarios, or pick remaining L0 scenarios from Section 5. External statements must still specify the platform, test doubles used, and unverified scope.

| Workspace | Unit | Integration | Standard process tests |
| --- | ---: | ---: | ---: |
| nuo-lib | 1038 | 24 | — |
| nuo-agent | 528 | 3 | — |
| nuo-server | 1225 | 12 | 53 |
| nuo-cli | 2399 | 1 | 6 |
| nuo-desktop | 116 | 1 | 2 |

## Historical State at Handoff

**When work paused, the workspace did not compile.** The first error was a missing `client` module in `nuo-host/src/data.rs`. The shared client has since been added; the host registry resolves active and offline session bindings, and the memory layer only receives resolved bindings. The task statement below records the state when work was paused.

### Original Continuation Task

> Continue P2 across the existing five development workspaces. First verify branches, uncommitted files, and actual dependencies, then fix the missing shared data client. Wire knowledge retrieval, memory lifecycle, and large-file analysis into Server, CLI, and Desktop, adding denial paths and real-host tests for every capability. Prove `rag`, `long-memory`, and `analysis` reach L2 in a single conformance report while preserving existing scenario floors. Explicitly document gaps where evidence is insufficient. Keep changes cross-platform, well-scoped, and KISS. Cleaning up unsound legacy implementations is allowed, while preserving user data, migration paths, and uncommitted work. Do not publish, commit, or touch release checkouts.

## 1. Confirm You Have the Original Workspaces

**The implementation spans unstaged changes and untracked files across five repositories.** Copying only this document, checking out the commits in the table below, or transferring only `git diff` will drop parts of the implementation. Work directly in the following directories on the same machine. When moving to another machine, transfer modified and newly added sources from all five workspaces while excluding secrets, personal data, and build directories. Commit hashes below identify the baseline only.

| Directory | Branch | HEAD at pause | Phase responsibility |
| --- | --- | --- | --- |
| `nuo-lib` | `main`, single checkout | `7e191d8` | Protocol, host data service, SDK, scenario catalog, and conformance runner |
| `nuo-agent` | `main`, single checkout | `182cd96` | Generic per-round retrieval interface and permission checks |
| `nuo-server` | `local` | `8133f8c` | Local identity, role and session bindings, SQLite, IPC, and real process tests |
| `nuo-cli` | `local` | `a761bdd` | CLI argument parsing, local IPC, and output |
| `nuo-desktop` | `local` | `828090f` | Interaction and adaptation for standalone mode and connected-host mode |

After every resume and before editing, read each repository's `AGENTS.md` and development checkout notes in its README, then run the following read-only check.

```sh
cd "$RUNNUO_WORKSPACE"
for repo in nuo-lib nuo-agent nuo-server-local nuo-cli-local nuo-desktop-local
do
  (
    cd "$repo" || exit 1
    pwd
    git status --short --branch --untracked-files=all
    git worktree list
    git rev-parse --short HEAD
    git diff --cached --stat
  )
done
```

- The primary checkouts under `../main/` are reserved for explicitly authorized integration and release work. Do not enter them during development. Keep local Cargo lock files, Netune pin overrides, and other parallel changes unstaged. Do not bulk-clean, reset, or overwrite Desktop Optics and UI changes.
- Published dependencies of consumer repositories may still point to `v0.0.2`. Active development resolves sibling sources through local patches such as each repository's `.cargo/config.toml`. Run `cargo tree --locked -i nuo-protocol` in each consumer repository to confirm paths resolve to the sibling `nuo-lib`. Also verify `nuo-agent` in Server and Desktop. Local verification does not mean published dependencies have been bumped.

## 2. Distinguish Existing Evidence First

The local P1 report lives at `nuo-lib/target/conformance/2026-12-26-p1-linux-x86_64/report.md` and `report.json` in the same directory, generated at 2026-12-26 15:14:41 UTC. Because that directory is a build artifact, it may not exist on another machine. The report recorded **65 passing checks** across a catalog of 25 scenarios and 29 capabilities: 2 scenarios (stock audit and human draft review) reached L3, 12 reached L2, and 11 remained at L0. P1 already covered durable waits, human responses, cancellation, restart recovery, controlled writes, and cross-client review paths. See `nuo-lib/docs/reference/durable-workflows.md`, `nuo-lib/examples/human-review/`, `nuo-lib/examples/stock/`, and `nuo-server/tests/e2e/schedules/` for existing implementations and regression examples.

| P2 scenario | Existing capabilities and gaps | P1 level | Behavior to prove in this round |
| --- | --- | --- | --- |
| `rag` | `retrieval` + missing `knowledge` | L0 | Authorized retrieval, traceable citations, recall stops after revocation or deletion, relevance threshold met |
| `long-memory` | `memory` + missing `retention` | L0 | Cross-session recall, role and project isolation, export, deletion, expiration |
| `analysis` | `workspace` + `workflow` + missing `dataset` | L0 | Process data exceeding the inline budget; verify results, authorization, expiration, and cleanup |

P2 initially had only partial early test records: 5 early retrieval tests, 7 early artifact tests, and 2 memory protocol tests had passed. Retrieval then gained concurrency and symlink checks, artifacts underwent a manifest refactor adding upload and streaming access, and memory gained persistence. **The latest combination had not yet compiled.** Artifact Clippy, persistence tests, and retrieval re-runs all hit the missing `client` module. There was no full P2 report or native Windows/macOS runtime evidence yet.

## 3. Code Already Written and Responsibilities

Paths below are relative to their respective repositories. Code listed as written still requires compilation, formatting, and verification.

### Shared Domain and Host Library · nuo-lib

| Entry point | Current implementation |
| --- | --- |
| `crates/nuo-protocol/src/lib.rs`, `src/knowledge.rs` | `ControlRequest::ManageKnowledge`, `Principal`, request enums, `RetrievalPassage`, and multi-source evidence `merge`. Round-robins across sources, deduplicates, enforces token limits, and wraps untrusted evidence in JSON annotations. |
| `crates/nuo-protocol/src/agent_manifest.rs` | Adds `knowledge:<collection>` and `artifacts` alongside `memory` and `package/tool`. Depends on an enabled memory scope only when automatic memory retrieval is used. |
| `crates/nuo-protocol/src/knowledge/{retrieval,memory,artifact}.rs` | Documents and ranking, frozen bindings and memory requests, artifact references and chunk validation. These types are the protocol source of truth. |
| `crates/nuo-tool-sdk/src/plugin_protocol.rs` | Re-exports `RetrievalPassage`, `ArtifactRef`, and `ArtifactPage` from the shared protocol. Exporting types does not itself grant plugins read access. |
| `crates/nuo-host/src/knowledge.rs` | `KnowledgeIndex` uses per-collection isolated directories, atomic catalogs, and immutable revisions. Retrieval uses Chinese and English lexical matching. Current limits: up to 256 documents per collection, 128 KiB per document, and 64 KiB result budget. |
| `crates/nuo-host/src/artifact.rs` | `ArtifactStore` supports upload, granting, revoking, pagination, chunk-by-chunk processing, deletion, and cleanup. Single-artifact limit is 256 MiB, upload chunk max 1 MiB, internal chunk 512 KiB, read page max 64 KiB. Incomplete upload timeout is 1 hour; published object TTL max is 30 days. |
| `crates/nuo-host/src/data.rs` | `DataStore::execute_owner` handles documents and artifacts; memory requires the host to resolve bindings. `evidence` takes a host-constructed `Reader` and deadline. Explicit `artifact:<UUID>` triggers summaries: text counts lines and longest line, and single-column integers compute min, max, and exact sum. Currently recognizes only the first valid whitespace-delimited reference. |

### Server, Agent, and Client Entry Points

- `nuo-server/src/transport/serve/connection.rs` already places `ManageKnowledge` in the `Access::Owner` restricted list; other connections must receive `owner_ipc_required`. Memory routes through `memory::lifecycle::manage`, while documents and artifacts run on a blocking thread via `DataStore`. Verify that remote authenticated connections are still denied, and review inherited plugin-management error wording.
- `nuo-server/src/composition/retrieval.rs` already integrates `Source::Data`, shared `merge`, and `memory::scope`. Constructs readers from the active role and session, checking `search_knowledge`, `analyze_artifact`, and wildcard denial rules. Reuses `RoundRetrieval` in `nuo-agent/crates/nuo-agent/src/runtime/host.rs` and per-round calls in `src/orchestration/execute.rs`.
- `nuo-server/src/memory/lifecycle.rs` resolves session, role, and project via active threads or persisted snapshots. Audit read/write and cache-invalidation paths in `src/memory/{mod,dialogue,profile,semantic}.rs`. Persistence lives in `crates/nuo-persistence/migrations/role_memory/0003_retention.sql`, `src/db/migrations/role_memory.rs`, `src/role_memory.rs`, and `src/role_memory/{lifecycle,profile}.rs`. Migration and expiration tests are written; verify legacy database upgrades as well as FTS, profile, and semantic index consistency.
- `nuo-cli/src/cli.rs` and `src/main.rs` already add `Mode::Data`, help text, and local `owner_extension` callbacks, depending on the still-missing shared client. IPC is implemented in `src/transport/control.rs`.
- **Desktop P2 integration has not started yet.** Existing P1 review functionality, standalone sessions, and connected mode can be reused. Server-side P2 process tests, scenario catalog registration, CI thresholds, and final usage docs are also not yet finished.

## 4. Development and Verification Steps at Handoff

### A. Restore the Shared Build First

Create `nuo-lib/crates/nuo-host/src/data/client.rs` implementing `USAGE` and async `command(&[String], call)`. The callback receives `nuo_protocol::knowledge::Request` and returns `Future<Output = Result<String, String>>`. Allow multiple calls within a single command for pagination. A successful command returns a single JSON result, and errors are returned explicitly to the caller. Pending command specifications:

| Command | Behavior and boundaries |
| --- | --- |
| `nuo data request FILE` | Reads a single strict JSON request locally; supports `-` for stdin with an explicit input size cap. Must reject server-side file paths or forged callers. |
| `nuo data list SCOPE`, `nuo data search SCOPE QUERY` | Admin inspection of collections or document search. Foreground admin results must not be injected automatically into model context. |
| `nuo data artifacts`, `nuo data analyze ID` | Lists visible references or computes statistics over verified chunks without stuffing raw large files into model context. |
| `nuo data upload FILE MEDIA_TYPE TTL_SECONDS` | Client opens a regular file, validates size, and sends Base64 chunks. Omits ID on the first chunk, then verifies the stable server-returned ID and exact `next_offset`. Verifies reference, total byte count, and full-object SHA-256 on the final chunk. Handles empty files, truncation, cancellation on failure, and incomplete upload cleanup. |
| `nuo data download ID OUTPUT` | Verifies ID, reference, offset, `ArtifactPage::decode`, and full-object SHA-256 page by page. Writes to a private temporary file first and publishes only after verification succeeds. Refuses to overwrite existing targets, cleans up its own temporary file on failure, and avoids changing permissions of existing parent directories. |

Save protocol examples as request files to help construct tests. Replace sample role and session IDs with real test bindings. Admin `readers` specify who is granted read access; caller identity is always determined by the host.

```json
{"kind":"documents","request":{"action":"put","scope":"manual","document":{"id":"refund","source":"policies/refund.md","text":"Refund verification token ALPHA-716","readers":[{"role":"analyst"}]}}}
```

```json
{"kind":"documents","request":{"action":"set_readers","scope":"manual","id":"refund","readers":[]}}
```

```json
{"kind":"memory","request":{"action":"export","session":"session-id","role":"analyst","limit":20}}
```

Memory operations also include `status`, `delete`, `clear`, and `retain`. The last three require `confirm: true`. Retention TTL ranges from 1 to 31,536,000 seconds; extending the policy must not resurrect already-expired data. Exports return at most 50 records per page, continuing via the response's `next` token passed in the request's `after` field; profile entries appear only in the first batch. Verify actual encoded page size and transport frame limits.

### B. Complete Host and Client Integration

1. **Separate management from reading.** Only local management entry points may invoke `execute_owner`. Roles and plugins can read only authorized content under their bound role or session. Confirm that empty reader lists, forged identities, stale bindings, role switches, and wildcard denials never leak unauthorized evidence. Check validation differences between admin collection names and manifest-declarable names so ingested collections remain searchable by expected roles.
2. **Desktop standalone mode.** Wire the shared command in `nuo-desktop/src/main.rs` after argument parsing and sandbox setup, using `platform::paths::get().data_dir` as the data root. Bind the active thread in `src/backend/local.rs::activate_session` via `KernelHost::with_retrieval`. Reuse the exact same permissions, deadlines, and merge logic. Start with the `default` collection and existing `developer` role, retrieving only when explicitly enabled and authorized. Verify actual `active_role()` and thread IDs first. Standalone mode must explicitly report missing capability when role memory storage is unavailable.
3. **Desktop connected mode.** Local daemon mode reuses Server bindings and IPC permissions. Remote mode rejects local management commands and never silently falls back to the local data directory. Expose user-accessible management and reference entry points and cover them with windowless tests. Preserve dependency direction across UI, transport, and domain logic.
4. **Retention boundaries.** Models see only evidence and summaries authorized for the current round. Test new retrieval requests after revocation, distinguishing new evidence from older conversation history and prior model answers. Deletion prevents subsequent reads without claiming to recall information already sent. Verify blocking work terminates on timeout and that partial statistics are never delivered on cancellation or checksum failure.

### C. Fill In Tests and Scenario Evidence

| Test layer | Existing entry points and missing behaviors |
| --- | --- |
| Shared protocol and host | `nuo-lib/crates/nuo-host/tests/integration/{knowledge,artifact}.rs` and matching protocol modules. Five fixed Chinese and five fixed English queries; each language independently requires 100% Hit@3 and at least 80% P@1, and unauthorized distractor documents must stay invisible. This dataset is for regression only. Add manifest, source merge, ACL, deadline, and cross-host consistency tests. |
| Artifacts and client | Add out-of-order chunks, replay, forged IDs, limit violations, empty files, restart resume, cancellation, expiry cleanup, corruption, revocation mid-`visit`, and callback failure. Verify stats with cross-chunk integer lines, overlong lines, missing trailing newlines, and binary payloads. Round-trip data exceeding the inline cap through the real client, checking summaries against disk bytes and ensuring failures do not overwrite targets. |
| Memory | Run `role_memory::lifecycle::tests` in `nuo-persistence`. Add Server management unit tests covering active and offline sessions, distinct roles and projects, pagination, confirmation, pre/post expiration, synchronous deletion of derived profiles on source delete, and verifying cleared records do not return after restart. Use isolated test databases only. |
| Server process | Register new modules such as `knowledge.rs` and `memory_lifecycle.rs` in `nuo-server/tests/e2e/main.rs`, reusing `support::Sandbox`, real CLI, daemon processes, and loopback models. Configure role manifests with `retrieval.auto = true` and `producers = ["knowledge:manual", "artifacts"]`. Capture actual model requests to verify unique tokens, citations, and budgets before grant, after grant, after revocation, and after deletion. Separately verify remote management denial and cross-session memory. |
| Scenario gates | Edit `nuo-lib/conformance/catalog.json` to register independent contract and runtime probes for `knowledge`, `retention`, and `dataset`. Use nextest list output to confirm exact binary IDs and full test names. Update `conformance/test_conformance.py` tests that assume `rag` is always a gap, retain negative examples for other uncovered scenarios, and verify downgrade when any prerequisite evidence is removed. Raise CI gates only where sufficient prerequisite suites run. |

### D. Verification and Delivery

Run targeted checks from each repository root first. On failure, work from the first actual failure; never count unrun or skipped tests as passing. The commands below rerun targeted checks.

```sh
cd "$RUNNUO_WORKSPACE/nuo-lib"
cargo check --locked -p nuo-protocol -p nuo-host -p nuo-tool-sdk
cargo nextest run --locked -p nuo-protocol -p nuo-host --no-tests fail \
  -E 'test(knowledge::) | test(artifact::) | test(data::)'
python3 -B -m unittest discover -s conformance

cd ../nuo-server-local
cargo nextest run --locked -p nuo-persistence --lib --no-tests fail -E 'test(role_memory::lifecycle::)'
cargo check --locked --workspace --all-targets
cd ../nuo-cli-local
cargo check --locked --workspace --all-targets
cd ../nuo-desktop-local
cargo check --locked --workspace --all-targets
```

Follow each repository's `.github/workflows/ci.yml` to complete `cargo fmt --all --check`, `python3 scripts/check_architecture.py`, Clippy, unit, integration, real process tests, and `git diff --check`. If unrelated parallel changes cause a failure, record the exact files and reasons. Shared libraries can run `cargo check --locked --tests --target <target> -p nuo-protocol -p nuo-host` for `x86_64-pc-windows-msvc` and `x86_64-apple-darwin`. Cross-target builds prove compilation compatibility only; runtime verification requires native runs on the target platform. Existing Server E2E entry points are gated by `cfg(unix)`.

Finally, run full conformance from `nuo-lib`. Read `conformance/README.md` first and ensure Python 3.11+, the repository-specified Rust toolchains, cargo-nextest, the `wasm32-unknown-unknown` target, and Desktop native dependencies are installed. Use a fresh output directory and keep the workspace and test vectors unchanged during the run.

```sh
cd "$RUNNUO_WORKSPACE/nuo-lib"
python3 -B -m conformance --all \
  --require stock-audit=L3 --require conversation=L2 --require monitoring=L2 \
  --require review=L2 --require declarative-view=L2 --require answer-review=L2 \
  --require human-review=L3 --require autonomy=L2 --require business=L2 \
  --require rag=L2 --require long-memory=L2 --require analysis=L2 \
  --output "target/conformance/p2-$(date -u +%Y%m%dT%H%M%SZ)"
```

Include that run's `report.md`, `report.json`, five-repository versions and resolved dependencies, usage examples for both clients, and any failed or unrun checks on delivery. L1 requires all contracts to pass, L2 adds real runtime evidence, and L3 requires standalone plugin end-to-end tests passing in the same run. The runner does not currently grant L4. Even when all three targets reach L2, external claims must remain scoped to verified scenarios, versions, platforms, and limits. Remaining scenarios continue to be prioritized by `gaps` and `unmet` in the report; do not claim full coverage of all AI scenarios.

## 5. Remaining Gaps After P2

Per the P1 report, eight L0 scenarios remain beyond this round's three targets. The table below helps split follow-up tasks; priorities are to be decided. They do not need to be implemented as part of P2.

| Scenario ID | Key verification still needed |
| --- | --- |
| `coding` | A single plugin edits, tests, and rolls back inside an authorized workspace while denying out-of-bounds access |
| `multi-model` | Step-by-step routing jointly validating provider permissions, privacy, price changes, budgets, and fallback |
| `media`, `voice` | Media job cancellation, recovery, and artifact authorization; real-time voice also requires capture consent, negotiation, backpressure, interruption, and device release |
| `computer-use` | Observation permissions, controlled actions, user takeover, and out-of-bounds abort |
| `mcp` | Authorized discovery of tools, resources, and prompt templates, change notifications, reconnection, and cancellation |
| `application-ui` | Third-party form submission, action authorization, cross-client semantic consistency, and rejection of stale commands |
| `marketplace` | Dependency upgrades and cross-platform enforced isolation for untrusted plugins; native tools currently run under the host account, and data ACLs cannot replace process isolation |

When advancing toward L3, prioritize creating example packages that external developers can install independently, driven end-to-end by a real host. Production acceptance additionally requires pinning plugin, model, platform, and dependency versions, pre-declaring quality, cost, and latency thresholds, and retaining repeated measurements, failure samples, and recovery records.

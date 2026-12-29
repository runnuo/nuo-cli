# AI Scenarios P3-E · Multi-Model Orchestration Acceptance

2026-12-27 01:51:09 (SGT) · Linux x86_64 · [Previous round](ai-scenarios-p3d-2026-12-27.md) · [Next: Image and Video Generation Acceptance](ai-scenarios-p3f-2026-12-27.md)

**Multi-model orchestration `multi-model` advanced from L0 to L3.** Across 25 scenarios, 9 reached L3, 12 reached L2, and 4 remained at L0. Compared with P3-D, 13 checks were added while all 131 prior checks remained passing. All other scenario levels remained unchanged. This run passed 144 checks and 16 minimum level requirements.

[Markdown report](../../../../nuo-lib/target/conformance/p3e-20261226T175026Z/report.md) · [JSON report](../../../../nuo-lib/target/conformance/p3e-20261226T175026Z/report.json) · [Install and trial run](../../../../nuo-lib/examples/multi-model/README.md) · [Server configuration](../../../../nuo-server/docs/how-to/apps.md#route-a-scheduled-workflow-by-role)

## Trying It Out

The [dual-model review package](../../../../nuo-lib/examples/multi-model/plugin.toml) invokes `explore` and `skill` sequentially through an ABI 2 native pipeline. The first step drafts an answer; the second receives the original task and draft, and its answer becomes the report. Roles and ordering are declared by the plugin. The local owner lists authorized connections, providers, models, and API base URLs per role in `server.toml`. App presets cannot grant these permissions.

After installing and configuring the event schedule per the [example](../../../../nuo-lib/examples/multi-model/README.md), verify the target endpoints, USD rate cards for the models, private-data grants, and budgets. Run the commands below to trigger a real request. To test only the call chain, run the loopback tests in the example directly.

```sh
nuo action --inspect review-example
nuo action review-example run review-001
nuo action --manage review-example
nuo-server schedule show review-example
```

`app.charges` records each step's role, request count, tokens, cost, and settlement completeness. Server logs let you verify candidate connections, providers, models, and whether requests were sent. `incomplete=true` means the bill may still have unaccounted portions; check provider records first.

## Evidence From This Round

| Area | Verified behavior |
| --- | --- |
| [Owner configuration](../../../../nuo-server/crates/nuo-persistence/src/config/schedules/routing.rs) | Roles must cover schedule and delegation scopes, up to 8 explicit routes, requiring positive lifetime budgets and rate caps. Private-data authorization spans the entire workflow. Rejects other schedules attempting to receive private results via `on_change` or `share_from`. |
| [Route resolution](../../../../nuo-server/crates/nuo-model-routing/src/routing/mod.rs) and [scheduled entry](../../../../nuo-server/src/hosting/registry/scheduled/routing.rs) | Re-resolves each candidate after queueing, verifying provider, connection, available model, credentials, effective URL, and declared context window. Checks catalog-overridden URLs and disables redirects. The default model never takes over a failed step. |
| [Single-step inference and metering](../../../../nuo-agent/crates/nuo-agent/src/interop/spawn/meter/inference.rs) | Sends only the current step's prompt, with no parent session history, tools, or implicit retries. Checks all time windows, tiers, and cache rates against the [published rate card](../../../../nuo-lib/crates/nuo-protocol/src/pricing/registry.rs). Estimates an upper cost bound using the full input window and max output, checks task, period, lifetime, and applicable connection quotas, and settles using actual usage and the rate card active at send time. |
| [Three real process tests](../../../../nuo-server/tests/e2e/schedules/app/multi_model.rs) | Installs the standalone package, triggers the schedule via CLI, verifies payloads, models, and credentials received by both loopback services, and confirms the default service receives no workflow requests. Simulates price hikes, endpoint changes, role mismatches, private-permission revocation, insufficient balance, rate limiting, HTTP 307, and revoking the fallback connection while a request is in flight. |

The normal path sends 2 requests; each model reports 5 input and 1 output token, billed at 14 and 28 nanodollars respectively. When the primary model's price exceeds the cap, the host skips it locally and the authorized reviewer model completes both steps for 56 nanodollars total. If the primary model receives a request and returns an explicitly non-billable HTTP 429, fallback to an authorized backup model occurs only when `fallback_on_rate_limit` is enabled, recording 3 requests and 56 nanodollars. Timeouts, disconnects, redirects, and malformed usage never trigger resends.

## Scope and Upgrade Notes

- Routing applies only to text inference inside scheduled workflows. Supports declarative OpenAI Chat Completions services using static API keys. Allows only HTTPS or HTTP targeting loopback IPs. Tool calls, page reads, and report sharing still require separate checks. Allowing the same provider to handle both steps does not guarantee independent dual-model review.
- Existing schedules may omit `routing`; interactive session model selection and metering rules are unchanged. Callers explicitly constructing Rust `AppPlan` values must add `routing: None` or supply an owner policy. This feature requires matching protocol, Agent, and Server sources.
- The owner is responsible for declaring whether data is private, verifying model context windows and pricing, and confirming HTTP 429 billing semantics. Rate cards come from provider packages currently loaded by the host; reload or restart after updating packages. Cost upper bounds assume services respect declared token limits and count cached usage within input tokens. Connection local daily and total caps read the existing cumulative ledger snapshot, so concurrent tasks may contend for remaining headroom. Standalone steps do not use session limits or non-USD local limits.
- This round used Linux x86_64, synthetic pricing, and loopback services. Real commercial model quality and billing were not tested, nothing ran natively on Windows or macOS, and L4 production status is not granted.

## Rerunning and development baseline

The full combination depends on all five sibling workspaces and local build dependencies; see the [conformance guide](../../../../nuo-lib/conformance/README.md). Reports live in the local build directory and must be regenerated after cleaning. [Server CI](../../../../nuo-server/.github/workflows/ci.yml) now enforces `multi-model=L3`.

```sh
cd "$RUNNUO_WORKSPACE/nuo-lib"
python3 -B -m unittest discover -s conformance
python3 -B -m conformance --all \
  --require stock-audit=L3 --require conversation=L2 --require monitoring=L2 \
  --require review=L2 --require declarative-view=L2 --require answer-review=L2 \
  --require human-review=L3 --require autonomy=L2 --require business=L2 \
  --require rag=L3 --require long-memory=L3 --require analysis=L3 \
  --require coding=L3 --require mcp=L3 --require application-ui=L3 --require multi-model=L3 \
  --output "target/conformance/p3e-$(date -u +%Y%m%dT%H%M%SZ)"
```

| Workspace | Baseline | Unit | Integration | Process |
| --- | --- | ---: | ---: | ---: |
| nuo-lib | `7e191d88` | 1043 | 32 | — |
| nuo-agent | `182cd969` | 536 | 3 | — |
| nuo-server | `8133f8cb` | 1239 | 12 | 53 |
| nuo-cli | `a761bdd9` | 2400 | 1 | 6 |
| nuo-desktop | `828090f0` | 118 | 1 | 2 |

Standard nextest suites across all five repositories passed 5,446 tests in total. The table lists actual pass counts, which overlap with scenario checks. Also passed: 21 Python tests, formatting and architecture checks across all five repositories, all-target compilation, Clippy, diff whitespace checks, and cross-compilation checks of `nuo-protocol` and `nuo-host` tests for Windows MSVC and macOS x86_64. Shared-library offline `cargo deny` passed, noting unused `BSL-1.0` in the license allowlist.

Conformance used local uncommitted code and path patches. Commit hashes identify baselines only; lock-file digests and dependency origins across all five workspaces match P3-D, and Netune remains at `9be5585d`.

## Next Steps

Remaining L0 scenarios are `media`, `voice`, `computer-use`, and `marketplace`. P3-F should tackle `media` next: use a controllable async generation service and standalone install package to verify job cancellation, restart recovery, and artifact authorization, confirming restarts never double-submit and cancellation or revocation blocks further artifact downloads.

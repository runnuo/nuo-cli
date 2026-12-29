# AI Scenarios P3-C · MCP Ecosystem Acceptance

2026-12-27 00:56:50 (SGT) · Linux x86_64 · [Previous round](ai-scenarios-p3b-2026-12-27.md) · [Next round](ai-scenarios-p3d-2026-12-27.md)

**MCP ecosystem `mcp` advanced from L0 to L3.** This single run passed 118 checks and 14 minimum level requirements. All 104 checks from P3-B were retained. Across 25 scenarios, 7 reached L3, 12 reached L2, and 6 remained at L0. All other scenario levels remained unchanged.

[Markdown report](../../../../nuo-lib/target/conformance/p3c-20261226T165340Z/report.md) · [JSON report](../../../../nuo-lib/target/conformance/p3c-20261226T165340Z/report.json) · [Example install and walkthrough](../../../../nuo-lib/examples/mcp/README.md) · [Role configuration and migration](../../../../nuo-server/docs/how-to/role-plugins.md#select-mcp-tools-for-a-role)

## What the Handbook Assistant Verified

The [end-to-end test](../../../../nuo-server/tests/e2e/mcp.rs) installs and activates the `guide` role from the `mcp-handbook` extension in a temporary instance. The host separately launches the [Python stdio server](../../../../nuo-lib/examples/mcp/server.py) from user configuration. Using a real Server process and WebSocket session, each round inspects both the tool list received by the loopback model and the round's reply.

| Action | Verified outcome |
| --- | --- |
| Initial connect | The server does not yet have user asset trust; connection is refused and no tools are callable. |
| Reconnect after trust | The role can invoke regular tool `lookup` and all four catalog operations. Server-permitted `archive` is omitted from the role manifest, so the model cannot see it. |
| Inspect v1 | Resource reads back `TRAVEL-411 v1`, and the prompt template with `team=Orchid` returns `BRIEF-517 v1 for Orchid`. Replies tag the MCP source. |
| Unauthorized requests | `private` appears in both allow and deny lists; `internal` is absent from the allow list. Both are hidden from catalog listings. Direct requests for both resources and both templates are rejected locally, and the server records `restricted_calls=0`. |
| Catalog change | `lookup` triggers resource and prompt list-changed notifications. The host refreshes tool descriptions over the existing connection. Listing, reading, and fetching templates all return v2. Restarting the demo process reverts to v1, distinguishing hot refresh from restart. |
| Revoke trust | Reconnection fails and the server's tool catalog clears. |

## Development and Migration Notes

- [Server configuration](../../../../nuo-server/crates/nuo-persistence/src/config/mcp.rs) enables resources by default, while prompts require explicitly setting `enable_prompts = true`. Operations are bounded by `allow_tools` and `deny_tools`. Resource URIs and prompt names use exact matching via `allow_resources`, `deny_resources`, `allow_prompts`, and `deny_prompts`, with deny taking precedence. An empty allowlist imposes no restriction at that layer.
- [Role permissions](../../../../nuo-agent/crates/nuo-tool-execution/src/tool_manager.rs) constrain discovery, activation, and dispatch together. New developer sessions explicitly include `mcp__*`. Older sessions preserve their frozen tool catalog; update the role and open a new session when new grants are needed.
- Server grants match the raw server name. For server names containing hyphens, non-ASCII characters, double underscores, trailing underscores, the reserved `x0_` prefix, or more than 40 characters, exposed tool names switch to a `mcp__x0_` plus digest prefix. During upgrades, run `/tools` in a new developer session, select a tool, and press Enter to verify its exposed name and source. Press `Alt-k` and select `MCP servers` to inspect connection status or reconnect. `list_resources`, `read_resource`, `list_prompts`, and `get_prompt` are reserved by the host; remote native tools with those names are not published.
- The [catalog adapter](../../../../nuo-server/src/integrations/mcp/client/resources.rs) validates arguments before sending, preserves pagination cursors after catalog filtering, and checks the URI of every returned content segment on reads. Prompt templates accept only `user` and `assistant` text, delivered inside tool replies as external data. System messages, embedded resources, and multimodal templates are rejected.
- The [runtime](../../../../nuo-server/src/integrations/mcp/runtime.rs) coalesces catalog notifications, serializes refreshes and config switches, and invalidates stale tool handles when servers are disabled, removed, or modified. Read-only requests reconnect and retry at most once on transport failure. Cancellation correlates with the original connection and request ID; whether the remote server actually stops remains up to the server.

## Rerunning and Evidence

Levels are determined by the [scenario catalog](../../../../nuo-lib/conformance/catalog.json) and same-run results. L1 verifies config and role snapshots. L2 adds dynamic dispatch, authorization, catalogs, reconnection, cancellation, and notifications. L3 further requires the standalone installed role to pass the process tests above. Server CI requires `mcp=L3`. See the [conformance guide](../../../../nuo-lib/conformance/README.md) for environment setup. Reports live in the local build directory and must be regenerated after cleaning.

```sh
cd "$RUNNUO_WORKSPACE/nuo-lib"
python3 -B -m unittest discover -s conformance
python3 -B -m conformance --all \
  --require stock-audit=L3 --require conversation=L2 --require monitoring=L2 \
  --require review=L2 --require declarative-view=L2 --require answer-review=L2 \
  --require human-review=L3 --require autonomy=L2 --require business=L2 \
  --require rag=L3 --require long-memory=L3 --require analysis=L3 \
  --require coding=L3 --require mcp=L3 \
  --output "target/conformance/p3c-$(date -u +%Y%m%dT%H%M%SZ)"
```

| Workspace | Baseline | Unit | Integration | Process |
| --- | --- | ---: | ---: | ---: |
| nuo-lib | `7e191d88` | 1039 | 31 | — |
| nuo-agent | `182cd969` | 531 | 3 | — |
| nuo-server | `8133f8cb` | 1234 | 12 | 53 |
| nuo-cli | `a761bdd9` | 2399 | 1 | 6 |
| nuo-desktop | `828090f0` | 116 | 1 | 2 |

The table lists actual pass counts from standard nextest suites, which overlap with scenario conformance. All five repositories passed formatting, architecture checks, all-target compilation, Clippy, and diff whitespace checks. All 19 Python runner tests and SDK example tests passed. Shared-library offline dependency checks passed, with `cargo deny` noting unused `BSL-1.0` in the allowlist.

Local uncommitted sources were used; commit hashes identify baselines only. All five lock-file digests match P3-B, `nuo-protocol` and `nuo-agent` resolve to sibling 0.0.2 development checkouts, Netune is `0.2.1` at `9be5585d`, and Desktop uses local `optics-app 0.0.128`. See `workspaces` in the JSON report for exact resolutions.

## Scope and Next Steps

- Runtime evidence is limited to Linux x86_64 and deterministic loopback models. Shared protocol, host, and tool SDK test code passed Windows MSVC and macOS x86_64 cross-compilation checks. There is no native cross-platform or L4 production evidence.
- Coverage is limited to the subset above of [MCP resources](https://modelcontextprotocol.io/specification/2025-06-18/server/resources) and [prompt templates](https://modelcontextprotocol.io/specification/2025-06-18/server/prompts). Arbitrary third-party servers, resource subscriptions, and URI template expansion were not verified. External processes run under the host account; authorization filters cannot restrict files a malicious server reads itself or content it fabricates.
- Remaining L0 scenarios are `multi-model`, `media`, `voice`, `computer-use`, `application-ui`, and `marketplace`. Next round should prioritize `application-ui`, reusing existing CLI and Desktop review tests while adding third-party form submission, action authorization, stale rejection, and cross-client consistency.

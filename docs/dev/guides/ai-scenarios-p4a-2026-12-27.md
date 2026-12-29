# AI Scenarios P4-A · Multi-Turn Streaming Conversation Acceptance

2026-12-27 16:01:43 (SGT) · Linux x86_64 · [Previous round](ai-scenarios-p3i-2026-12-27.md) · [Next: Scheduled Monitoring Acceptance](ai-scenarios-p4b-2026-12-27.md)

**`conversation` advanced from L2 to L3.** A real daemon installed the standalone `studio-chat` provider and verified incremental streaming, cancellation, resuming conversations after restart, and revocation. This round passed all 222 checks and 20 minimum level requirements. All 215 results from P3-I remained passing, with 2 new runtime checks and 5 standalone plugin process tests added. Across 25 scenarios, 14 reached L3 and 11 reached L2.

[Markdown report](../../../../nuo-lib/target/conformance/p4a-20261227T080016Z/report.md) · [JSON report](../../../../nuo-lib/target/conformance/p4a-20261227T080016Z/report.json) · [Local example](../../../../nuo-lib/examples/conversation/README.md) · [CLI usage](../../reference/commands.md#streaming-a-headless-conversation) · [Server revocation rules](../../../../nuo-server/docs/how-to/provider-plugins.md#streaming-chat-and-revocation)

## Trying It Out

Start the Python loopback service, create a temporary instance, and install `studio-chat` per the [example](../../../../nuo-lib/examples/conversation/README.md). Run the commands below with the same project, role, and `NUO_HOME`.

```sh
nuo --headless --json -p 'Remember codeword: MINT'
nuo --headless --json --resume -p 'What is the codeword?'
nuo thread ls --json
```

Confirm both rounds share the same `session_init.session_id`. `provider` reports the local connection name `echo-demo`, and `model` is `echo-1`. The demo service is stateless; on the second round it relies on the history sent by the host to reply "Your codeword is MINT.". `round_completed.response` contains all concatenated deltas. `--resume` selects the most recent matching session; omitting it starts a new conversation.

## Fixes and Behavior Changes

- **Cancelling an in-flight reply.** Previously, Ctrl+C could let the CLI exit immediately while the server stayed `running`. Now the [headless CLI](../../../src/shell/headless.rs) sends `Interrupt` to the server and waits up to 5 seconds for interruption confirmation. User interruption emits `round_interrupted` and exits non-zero. On timeout, inspect session state before retrying. If superseded by a newer request, it does not terminate the superseding session. Receiving an early `Exit` no longer treats a partial reply as success.
- **Revoking chat access for an installed provider.** Previously, declarative packages could still receive new messages after running revoke. Now `nuo-server plugin revoke provider studio-chat` blocks the provider from receiving subsequent chat requests, setting `admission` to `revoked` in the list output. After checking the digest and endpoint, running `nuo-server plugin approve provider studio-chat` returns the example to `not_required`. Restoring chat access for a declarative package never grants WASM execution privileges.
- [Credential resolution](../../../../nuo-server/src/composition/provider_registry/chat.rs) validates the active route against the provider ID and installed digest. Already-connected sessions are equally bound by the [admission record](../../../../nuo-server/crates/nuo-plugin-host/src/provider_plugins.rs). Explicit denial persists across restarts and version replacements. Uninstalling clears the record; reinstalling requires evaluating access again. Wire stays at 52 with no database migration.

## Conformance Evidence

[Five process tests](../../../../nuo-server/tests/e2e/conversation.rs) start from an empty instance using a standalone provider manifest, a dummy local credential, and a loopback HTTP endpoint. The instance declares no separate model provider of the same name.

| Check | Pass criteria |
| --- | --- |
| Streaming output | While the [loopback service](../../../../nuo-server/tests/e2e/support/mock.rs) pauses mid-stream, the CLI has already emitted the first text chunk. Once released, concatenated deltas match the complete answer, with correct model, path, and auth header. |
| Multi-turn and restart | After two turns, the original session ID and four messages query identically before and after restart. The next turn's request includes ordered user and assistant history, while a new session carries none of it. |
| User interrupt | Sends SIGINT to the CLI after the first chunk, confirming `reason=user` and non-zero exit. Upstream sees a disconnect before sending the remainder. The same session can continue, and the unfinished assistant text does not enter the next model request. |
| Revocation and restore | Rejects continued chat and post-restart new requests without retrying or sending denied content to the provider. Re-approving restores chat. |
| Connected session | Waits until the session reports ready, revokes the provider, then sends the first message. Provider receives zero inference and zero title requests. |

The [standalone CLI peer tests](../../../tests/e2e/wire_fixture.rs) additionally verify that early exit and completion events from later rounds cannot trigger false positives. Manually verified resume, restart, Ctrl+C, revocation, continued denial after upgrading from 1.0.0 to 1.0.1, re-approval, uninstall, and reinstall using the real binaries and the [Python demo service](../../../../nuo-lib/examples/conversation/demo_service.py).

## Usage Boundaries

This round verified a declarative Chat Completions provider with synthetic content on local Linux x86_64. Commercial model quality, real billing, and native Windows or macOS execution were not verified; L4 is not granted. Revocation cannot retract already-delivered content, and in-flight requests must be interrupted separately. User-declared endpoints and dedicated grants for media, voice, and computer use continue to follow their own rules.

## Rerunning and development baseline

`nuo-lib` CI requires `conversation=L1`, while Server CI was raised to `conversation=L3`. Only local verification was run for this round. Reports live in the build directory; after cleaning, rerun per the [conformance guide](../../../../nuo-lib/conformance/README.md).

```sh
cd "$RUNNUO_WORKSPACE/nuo-lib"
python3 -B -m unittest discover -s conformance
python3 -B -m conformance --suite protocol --suite server --require conversation=L3
```

Standalone reruns of both suites passed all 56 protocol and 116 server checks. Full reruns additionally require Desktop dependencies matching the lock file: sibling Optics is at 0.0.129 while Desktop pins 0.0.128. This run reused the [temporary config approach from P3-I](ai-scenarios-p3i-2026-12-27.md#rerunning-and-development-baseline), bind-mounting a config copy pointing to `v0.0.128` (`f455935c`) sources and native build outputs solely for Desktop Cargo processes. Default workspace paths still point to 0.0.129.

```sh
python3 -B -m conformance --all \
  --require stock-audit=L3 --require conversation=L3 --require monitoring=L2 \
  --require review=L2 --require declarative-view=L2 --require answer-review=L2 \
  --require human-review=L3 --require autonomy=L2 --require business=L2 \
  --require rag=L3 --require long-memory=L3 --require analysis=L3 \
  --require coding=L3 --require mcp=L3 --require application-ui=L3 \
  --require multi-model=L3 --require media=L3 --require voice=L3 \
  --require computer-use=L3 --require marketplace=L3 \
  --output "target/conformance/p4a-$(date -u +%Y%m%dT%H%M%SZ)"
```

| Workspace | Baseline | Unit | Integration | Process |
| --- | --- | ---: | ---: | ---: |
| nuo-lib | `7e191d88` | 1062 | 32 | — |
| nuo-agent | `182cd969` | 536 | 3 | — |
| nuo-server | `8133f8cb` | 1264 | 12 | 53 |
| nuo-cli | `a761bdd9` | 2414 | 1 | 7 |
| nuo-desktop | `828090f0` | 118 | 1 | 2 |

Standard nextest suites across all five repositories passed 5,505 tests in total, overlapping with scenario conformance. Also passed: 26 Python conformance tests, 14 Wire smoke checks, formatting and architecture checks across all five repositories, all-target compilation, Clippy (warnings as errors), CLI build check with default features disabled, and cross-compilation checks of `nuo-protocol` and `nuo-host` tests on Windows MSVC and macOS x86_64. Shared-library offline `cargo deny` passed, still noting unused `BSL-1.0` in the license allowlist.

Commit hashes mark development baselines only; conformance included local uncommitted sources. Lock-file digests and reported dependency info across all five repositories match P3-I, and Netune remains at `9be5585d`.

## Next Steps

P4-B should add standalone plugin tests for scheduled monitoring `monitoring`: install a patrol package on a real host and run its schedule, re-check stale evidence under the original schedule after restart, verify settled requests are not re-sent, and confirm dispatch stops after revocation.

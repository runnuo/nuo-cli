# AI Scenarios P3-G · Real-Time Voice Acceptance

2026-12-27 14:24:38 (SGT) · Linux x86_64 · [Previous round](ai-scenarios-p3f-2026-12-27.md) · [Next: Controlled Computer Use Acceptance](ai-scenarios-p3h-2026-12-27.md)

**Real-time voice `voice` advanced from L0 to L3.** This single run passed 178 checks and 18 minimum level requirements. All 158 checks from P3-F were retained, with 4 new protocol checks, 11 runtime checks, and 5 standalone plugin process tests added. Across 25 scenarios, 11 reached L3, 12 reached L2, and 2 remained at L0. All other scenario levels remained unchanged.

[Markdown report](../../../../nuo-lib/target/conformance/p3g-20261227T061659Z/report.md) · [JSON report](../../../../nuo-lib/target/conformance/p3g-20261227T061659Z/report.json) · [Local example](../../../../nuo-lib/examples/voice/README.md) · [CLI flags](../../reference/commands.md#streaming-voice) · [Wire 51](../../../../nuo-lib/docs/reference/wire-51.md) · [Provider interface](../../../../nuo-server/docs/how-to/provider-plugins.md#streaming-voice)

## Upgrade and Trial Run

**Wire 51 is handshake-incompatible with Wire 50.** Two new messages, `Voice` and `VoiceEvent`, were added. Upgrade the daemon, CLI, Desktop, and external clients together, stopping the old daemon before starting the new version. No session database migration is needed. Existing providers may omit `[voice]`. Rust callers explicitly constructing `ProviderPluginManifest` must set `voice: None` or provide voice model declarations.

Follow the [local example](../../../../nuo-lib/examples/voice/README.md) to create an isolated instance, install `studio-voice`, authorize the loopback endpoint in Server's `voice.toml`, and start the echo service. The manual Python demo uses `websockets`, while automated conformance uses a Rust test service. Run the commands below from `nuo-lib` with the same `NUO_HOME`. Input is one second of synthesized tone; output must point to a new path.

```sh
python3 -B examples/voice/demo_service.py --tone "$NUO_HOME/test.pcm"
nuo voice studio-voice --consent --input "$NUO_HOME/test.pcm" --output "$NUO_HOME/echo.pcm"
cmp "$NUO_HOME/test.pcm" "$NUO_HOME/echo.pcm"
nuo voice studio-voice --consent --interrupt-after 3 \
  --input "$NUO_HOME/test.pcm" --output "$NUO_HOME/first.pcm"
head -c 1920 "$NUO_HOME/test.pcm" | cmp - "$NUO_HOME/first.pcm"
```

## Evidence From This Round

| Area | Verified behavior |
| --- | --- |
| [Voice contract](../../../../nuo-lib/crates/nuo-protocol/src/voice.rs) | Providers declare exact models and supported formats. Clients explicitly consent to capture for the session, and both sides negotiate sample rate. Accepts only mono 16-bit signed little-endian PCM in 20 ms frames: 640 bytes at 16 kHz or 960 bytes at 24 kHz. |
| [CLI](../../../src/transport/voice.rs) and [audio I/O](../../../src/transport/voice/devices.rs) | Opens files or pipes only after negotiation succeeds. Capture and playback advance independently. After input EOF, waits for remaining playback; stops capture and playback and drops late audio on active interrupt, Ctrl+C cancel, disconnect, or revocation. |
| [Server flow control](../../../../nuo-server/src/voice/flow.rs) | Both directions start at sequence 0 with at most one unacknowledged frame in flight per direction. Out-of-order, duplicate, over-quota, wrong-length frames, or premature closes tear down the connection. |
| [Grants](../../../../nuo-server/src/providers/grants.rs) and [upstream connection](../../../../nuo-server/src/voice/provider.rs) | Each session takes an exclusive owner IPC connection. Only installed declarative providers and exact authorized endpoints are allowed. Re-checks grants and plugin digest before bidirectional audio forwarding and periodically during the session. |
| [Five standalone process tests](../../../../nuo-server/tests/e2e/voice.rs) | Installs the plugin via a real daemon and streams bidirectionally. Verifies remote and shared-connection rejection, no outbound call without consent, redirect rejection, excess frame sending, cancellation during hung negotiation, interruption during bidirectional waits, and re-consent after revocation or drop. |

Separately verified files and Unix pipes in an isolated `--zero-tcp` instance with the real CLI and [echo service](../../../../nuo-lib/examples/voice/demo_service.py). Across 50 frames each at 16 kHz and 24 kHz, echoed payloads of 32,000 bytes and 48,000 bytes matched input byte-for-byte. Interrupting after 3 frames returned only the first 3 frames. Under blocked input, Ctrl+C, revocation, daemon restart, and upstream exit each caused the client to exit cleanly. After restart, re-consenting opened a new session.

Opening eight simultaneous sessions via a standalone IPC client caused the ninth to receive `busy`, and cancelling one immediately freed a slot. Unacknowledged audio closes after ~5 seconds, and idle streams close after ~30 seconds. The standalone [Node client](../../../../nuo-server/tests/daemon-smoke.mjs) verified old-version rejection alongside current-version thread control, monitoring, and subscriptions.

## Usage Boundaries

- Commands operate on raw PCM files and Unix pipes. `--consent` applies only to the single invocation. Starting, stopping, and buffering external recording/playback programs is controlled by the caller. Aborting cannot retract samples already sent, written, or buffered externally.
- Server connects to anonymous WebSocket providers, requiring HTTPS base URLs or HTTP on loopback IPs. Voice grants are independent of chat and media grants. Sessions terminate once missing grants or plugin changes are detected; a brief removal and restoration between checks may go unobserved.
- Disconnects never auto-resume or replay; reconnecting requires fresh consent and format negotiation. Server does not write audio to session history; verify upstream data retention policies separately.
- This round verified synthetic audio and loopback services only. Real microphones, speakers, audio drivers, commercial voice models, billing, and WAN call latency were not verified. No native Windows or macOS runtime acceptance was performed, and L4 is not granted.

## Rerunning and development baseline

The full combination uses all five sibling workspaces and local path dependencies. Reports live in the local build directory; after cleaning, rerun per the [conformance guide](../../../../nuo-lib/conformance/README.md). `nuo-lib` CI requires `voice=L1`. Server CI also runs the CLI suite and requires `voice=L3`.

```sh
cd "$RUNNUO_WORKSPACE/nuo-lib"
python3 -B -m unittest discover -s conformance
python3 -B -m conformance --all \
  --require stock-audit=L3 --require conversation=L2 --require monitoring=L2 \
  --require review=L2 --require declarative-view=L2 --require answer-review=L2 \
  --require human-review=L3 --require autonomy=L2 --require business=L2 \
  --require rag=L3 --require long-memory=L3 --require analysis=L3 \
  --require coding=L3 --require mcp=L3 --require application-ui=L3 \
  --require multi-model=L3 --require media=L3 --require voice=L3 \
  --output "target/conformance/p3g-$(date -u +%Y%m%dT%H%M%SZ)"
```

| Workspace | Baseline | Unit | Integration | Process |
| --- | --- | ---: | ---: | ---: |
| nuo-lib | `7e191d88` | 1051 | 32 | — |
| nuo-agent | `182cd969` | 536 | 3 | — |
| nuo-server | `8133f8cb` | 1250 | 12 | 53 |
| nuo-cli | `a761bdd9` | 2407 | 1 | 6 |
| nuo-desktop | `828090f0` | 118 | 1 | 2 |

Standard nextest suites across all five repositories passed 5,472 tests in total, overlapping with scenario conformance. Also passed: 23 Python tests, formatting, architecture checks, all-target compilation, Clippy (warnings as errors), diff whitespace checks across all five repositories, and cross-compilation checks of `nuo-protocol` and `nuo-host` tests on Windows MSVC and macOS x86_64. Shared-library offline `cargo deny` passed, noting unused `BSL-1.0` in the license allowlist.

Commit hashes mark development baselines only; tests ran on local uncommitted sources. Lock-file digests and dependency info across all five repositories are unchanged from P3-F, and Netune remains at `9be5585d`.

## Next Steps

Remaining L0 scenarios are `computer-use` and `marketplace`. P3-H should prioritize `computer-use`: verify permitted observation and operation scopes inside an isolated test surface first, bind user grants to the current target, reject stale or out-of-bounds actions, and confirm takeover, revocation, and disconnects immediately block subsequent actions.

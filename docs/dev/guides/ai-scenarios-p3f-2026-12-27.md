# AI Scenarios P3-F · Image and Video Generation Acceptance

2026-12-27 14:00:51 (SGT) · Linux x86_64 · [Previous round](ai-scenarios-p3e-2026-12-27.md) · [Next: Real-Time Voice Acceptance](ai-scenarios-p3g-2026-12-27.md)

**Image and video generation `media` advanced from L0 to L3.** This single run passed 158 checks and 17 minimum level requirements. All 144 checks from P3-E were retained and 14 checks were added. Across 25 scenarios, 10 reached L3, 12 reached L2, and 3 remained at L0. All other scenario levels remained unchanged.

[Markdown report](../../../../nuo-lib/target/conformance/p3f-20261227T055916Z/report.md) · [JSON report](../../../../nuo-lib/target/conformance/p3f-20261227T055916Z/report.json) · [Local example](../../../../nuo-lib/examples/media/README.md) · [CLI commands](../../reference/commands.md#generating-images-and-videos) · [Provider interface](../../../../nuo-server/docs/how-to/provider-plugins.md#asynchronous-image-and-video-jobs)

## Trying It Out

Follow the [example steps](../../../../nuo-lib/examples/media/README.md) to launch the local demo service, install `studio-media`, and authorize the same endpoint in Server's `media.toml`. The image example needs only the Python standard library; the video example also requires FFmpeg. The demo generates solid-color swatches derived from the prompt digest to make file and lifecycle verification straightforward. Because jobs live only in memory, keep the demo service running while testing daemon restarts.

```sh
job=$(python3 -c 'import uuid; print(uuid.uuid4())')
nuo data media submit studio-media image "$job" 'Lake color swatch'
nuo data media status "$job"
# Once status is ready, download to a new file and revoke further access
nuo data media download "$job" preview.png
nuo data media revoke "$job"
```

Use `video` and a fresh UUIDv4 to submit video jobs. Cancel an unfinished job with `nuo data media cancel "$job"`. Command-line arguments and shell history may retain prompts; pass private inputs via stdin using `nuo data request -`.

## Verified in This Round

| Area | Verified behavior |
| --- | --- |
| [Provider and job protocol](../../../../nuo-lib/crates/nuo-protocol/src/media.rs) | Providers declare image and video models independently under `[media]`. Requests constrain action, target, job ID, prompt, and pagination bounds. Clients cannot specify download URLs, working directories, or reader identities. |
| [Background execution](../../../../nuo-server/src/media/mod.rs) and [persistent records](../../../../nuo-server/src/media/store.rs) | Records job ID, destination, model, and plugin revision before sending, removing the queued prompt before submission. On restart, scans jobs automatically: unsent jobs re-queue, and previously attempted submissions poll by original ID. Retrying with the same ID and parameters is idempotent; differing parameters are rejected. |
| [HTTP adapter](../../../../nuo-server/src/media/provider.rs) | Enforces request timeouts, file size limits, content types, and container structure. Pins destination, rejects redirects, and rejects status responses carrying URLs. Cancellation has dedicated capacity; HTTP 202 indicates acceptance only. |
| [Controlled download](../../../../nuo-lib/crates/nuo-host/src/data/client.rs) | Stores artifacts in an isolated directory. Re-checks live authorization and original plugin revision on every page. The client verifies artifact ref, offset, length, and SHA-256 before publishing without overwriting existing files. |
| [Three process tests](../../../../nuo-server/tests/e2e/media.rs) | Installs the standalone provider, force-stops and restarts the daemon for both image and video jobs, confirming each job submits only once. Holds polling open, cancels and waits for the second DELETE, then releases a late success response. Verifies revocation, missing grant file, remote requests, wrong targets, HTTP 307, and corrupt PNGs cannot bypass delivery checks. |

Separately generated, downloaded, and verified both formats in an isolated instance using the real CLI and [demo service](../../../../nuo-lib/examples/media/demo_service.py). `ffprobe` confirmed a 160 × 90 PNG and MPEG-4 video. Starting the daemon with `--idle-exit 1` and submitting three jobs kept the process alive through 69 consecutive seconds with no client connections, and all three jobs finished cleanly.

## Upgrades and Boundaries

- Existing providers may omit `media`. Rust callers explicitly constructing `ProviderPluginManifest` must supply `media: None` or model declarations. Exhaustive matches on `knowledge::Request` must handle the `Media` variant. Upgrade protocol, host, CLI, and Server together.
- This round opens only local owner IPC using anonymous HTTP/1 services. Allows only HTTPS or HTTP targeting loopback IPs. Caps: 64 active jobs, 8,192-byte prompts, 16 MiB per file. Both the job wait deadline and post-publish artifact retention are 24 hours; job IDs and deduplication records persist afterward.
- Persisting intent before sending prevents duplicate submissions, but if the process crashes after persisting and before sending, the upstream service may have no job; check the original ID before creating a new one. Cancellation halts local delivery immediately, with `cancel_confirmed` distinguishing confirmed cancellation from unconfirmable states. Revocation does not replace upstream cancellation. Downloaded files and incurred charges cannot be undone.
- Authorization is re-checked on every job step and download. If a grant is removed and restored between checks, the host will not observe the brief gap. Use explicit `revoke` for permanent revocation. Container checks do not decode media frames. Conformance does not cover commercial provider auth, billing, generation quality, player compatibility, or native cross-platform execution; L4 is not granted.

## Rerunning and development baseline

The full combination uses all five sibling workspaces and local dependencies. Reports live in the local build directory; after cleaning, regenerate per the [conformance guide](../../../../nuo-lib/conformance/README.md). `nuo-lib` CI requires `media=L1`; Server CI requires `media=L3`.

```sh
cd "$RUNNUO_WORKSPACE/nuo-lib"
python3 -B -m unittest discover -s conformance
python3 -B -m conformance --all \
  --require stock-audit=L3 --require conversation=L2 --require monitoring=L2 \
  --require review=L2 --require declarative-view=L2 --require answer-review=L2 \
  --require human-review=L3 --require autonomy=L2 --require business=L2 \
  --require rag=L3 --require long-memory=L3 --require analysis=L3 \
  --require coding=L3 --require mcp=L3 --require application-ui=L3 \
  --require multi-model=L3 --require media=L3 \
  --output "target/conformance/p3f-$(date -u +%Y%m%dT%H%M%SZ)"
```

| Workspace | Baseline | Unit | Integration | Process |
| --- | --- | ---: | ---: | ---: |
| nuo-lib | `7e191d88` | 1047 | 32 | — |
| nuo-agent | `182cd969` | 536 | 3 | — |
| nuo-server | `8133f8cb` | 1246 | 12 | 53 |
| nuo-cli | `a761bdd9` | 2400 | 1 | 6 |
| nuo-desktop | `828090f0` | 118 | 1 | 2 |

Standard nextest suites across all five repositories passed 5,457 tests in total, overlapping with scenario checks. Also passed: 22 Python tests, formatting, architecture checks, all-target compilation, Clippy, diff whitespace checks across all five repositories, and cross-compilation checks of `nuo-protocol` and `nuo-host` tests on Windows MSVC and macOS x86_64. Shared-library offline `cargo deny` passed, noting unused `BSL-1.0` in the license allowlist.

Commit hashes identify baselines only. This round used local uncommitted sources and path patches; lock-file digests and dependency info across all five repositories match P3-E, and Netune remains at `9be5585d`.

## Next Steps

Remaining L0 scenarios are `voice`, `computer-use`, and `marketplace`. P3-G should tackle `voice` next: start with synthetic audio and a loopback service to verify capture consent, format negotiation, backpressure, interruption, and revocation, checking that capture and playback resources are released on disconnect. Native tests with real microphones and speakers will be recorded separately.

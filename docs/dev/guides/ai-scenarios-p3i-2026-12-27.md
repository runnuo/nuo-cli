# AI Scenarios P3-I · Third-Party Plugin Isolation Acceptance

2026-12-27 15:40:56 (SGT) · Linux x86_64 · [Previous round](ai-scenarios-p3h-2026-12-27.md) · [Next: Multi-Turn Streaming Conversation Acceptance](ai-scenarios-p4a-2026-12-27.md)

**`marketplace` advanced from L0 to L3 for local static tools on Linux x86_64.** This round passed 215 checks and 20 minimum level requirements. All 199 checks from P3-H were retained, with 3 new contract checks, 9 runtime checks, and 4 standalone plugin process tests added. Across 25 scenarios, 13 are at L3, 12 at L2, and none at L0 or L1.

[Markdown report](../../../../nuo-lib/target/conformance/p3i-20261227T073833Z/report.md) · [JSON report](../../../../nuo-lib/target/conformance/p3i-20261227T073833Z/report.json) · [Static math tool example](../../../../nuo-lib/examples/marketplace/README.md) · [Server isolation rules](../../../../nuo-server/docs/how-to/isolated-tools.md)

## Installation and Approval

Wire stays at 52. Use matching `nuo-server` client and daemon binaries. Create a temporary instance and build `sealed-math` per the [example](../../../../nuo-lib/examples/marketplace/README.md); after confirming `nuo status --check` succeeds, run:

```sh
nuo-server plugin check "$pkg"
nuo-server plugin install "$pkg" --isolated
nuo-server plugin list --json
```

- `--isolated` constrains the installation source. Initial install status should be `pending`. Verify `runtime` is `isolated-stdio`, and that the ID, version, and digest match the check output. Regular `stdio` tools still run with the host account's privileges; setting `confined = true` alone does not provide process isolation.
- Once verified, run `nuo-server plugin approve tool sealed-math`. Approval applies to the digest present at execution time; avoid concurrent installs between inspection and approval. Confirm `trusted` and the digest in the list output. Roles invoking the tool require matching bindings; invoke it in a new session after approval.
- Upgrade with `nuo-server plugin install "$pkg" --isolated --force`. Content changes must bump SemVer precedence and cannot switch isolation mode. If dependency checks fail or installed roles become incompatible, the previous version is kept. Compatible upgrades report `digest_changed` and require re-review and re-approval.
- Revoke with `nuo-server plugin revoke tool sealed-math`. Corrupted binaries cannot be approved, though prior grants can still be revoked. When the manifest remains readable, the owner can force-uninstall a corrupted package; check dependencies before uninstalling.

## Implementation and Verification

| Area | Verified behavior |
| --- | --- |
| [Manifest contract](../../../../nuo-lib/crates/nuo-protocol/src/plugin/isolated.rs) | Accepts only a single identically named static binary and a single tool name; rejects extra permissions, unknown fields, other dependencies, and version downgrades. |
| [Install and replacement](../../../../nuo-server/crates/nuo-plugin-host/src/lifecycle/isolated.rs) | Pins the manifest and binary in a private directory and re-validates on the daemon. Rejects symlinks, mixed-package activation, and offline auto-approval. |
| [Linux launcher](../../../../nuo-lib/crates/nuo-host/src/isolated_tool/linux.rs) | Validates static ELF binaries up to 32 MiB, seals the binary, clears the environment, and closes extra file descriptors. Isolates namespaces with Bubblewrap, mounting only `/tool` inside a read-only root. seccomp restricts syscalls via an allowlist. Caps address space at 256 MiB and CPU time at 30 seconds. |
| [Tool invocation](../../../../nuo-server/crates/nuo-plugin-host/src/tool/isolated.rs) | Spawns a fresh process for discovery and for each invocation. Re-checks grants before launch, before sending arguments, and after receiving output. Sends only validated flat arguments; disables callbacks, interactive input, and automatic retrieval. Enforces a 10-second per-call timeout, 64 KiB frame limit, text replies up to 16 KiB, and clean exit status. |
| [Four process tests](../../../../nuo-server/tests/e2e/marketplace.rs) | Installs over owner IPC; after restart, the loopback model invokes `sealed_math` and gets `6 × 7 = 42`. Verifies unapproved, revoked, corrupted payload, dependency conflict, re-review on compatible upgrade, and downgrade prevention. |

The [test binary](../../../../nuo-lib/examples/marketplace/probe.c) attempts to read and write a sentinel file, create a new file, spawn a child process, and open a network socket, proceeding with calculation only if every attempt fails with `EPERM`. Separately verified install, digest checks, approval, upgrade from 1.0.0 to 1.0.1, re-approval, revocation, and force-uninstall after corruption on a `--zero-tcp` instance.

## Usage Boundaries

- Verified only for locally installed Linux x86_64 static computation tools. When isolation drivers, permissions, or handshakes fail, the tool is unavailable; falling back to regular `stdio` is forbidden. Successful installation and approval do not by themselves guarantee the binary can launch.
- Arguments may contain sensitive data, and both descriptions and outputs come from external tools. Revocation cannot retract already-sent data. Never run third-party build or install scripts directly on the host.
- Online marketplaces, signatures and publisher identity, commercial model quality, and native Windows or macOS runtimes were not verified; L4 is not granted. Trust boundaries for regular native plugins remain unchanged.

## Rerunning and development baseline

Local reports live in the build directory; after cleaning, rerun per the [conformance guide](../../../../nuo-lib/conformance/README.md). Requires a C toolchain supporting `cc -static`, unprivileged user namespaces, seccomp, and Bubblewrap (0.11.2 on this machine). `nuo-lib` CI added `marketplace=L1`, and Server CI added `marketplace=L3`. Remote CI was not run for this round.

```sh
cd "$RUNNUO_WORKSPACE/nuo-lib"
python3 -B -m unittest discover -s conformance
python3 -B -m conformance --suite protocol --suite server --require marketplace=L3
```

Full reruns also require aligned Desktop dependencies. The sibling Optics checkout is now at 0.0.129, while Desktop's lock file pins 0.0.128, so running `--locked` directly against the default path fails. This run took the `f455935c74fac298ea67e0bfa4c7303b716f69a2` source matching tag `v0.0.128` from the Cargo cache and built the shared library with Clang and Meson in a temporary directory. A copy of Desktop's `.cargo/config.toml` was placed in the temporary directory with `../../optics/crates` and `../../optics/build` pointed to the absolute paths of that source and build directory, then bind-mounted over the original config path via `bwrap --ro-bind` exclusively for Desktop's Cargo subprocesses. All other workspaces invoked Cargo directly. Repository configs, the sibling Optics checkout, and lock files were left untouched. Environments with matching versions can run the command below directly.

```sh
python3 -B -m conformance --all \
  --require stock-audit=L3 --require conversation=L2 --require monitoring=L2 \
  --require review=L2 --require declarative-view=L2 --require answer-review=L2 \
  --require human-review=L3 --require autonomy=L2 --require business=L2 \
  --require rag=L3 --require long-memory=L3 --require analysis=L3 \
  --require coding=L3 --require mcp=L3 --require application-ui=L3 \
  --require multi-model=L3 --require media=L3 --require voice=L3 \
  --require computer-use=L3 --require marketplace=L3 \
  --output "target/conformance/p3i-$(date -u +%Y%m%dT%H%M%SZ)"
```

| Workspace | Baseline | Unit | Integration | Process |
| --- | --- | ---: | ---: | ---: |
| nuo-lib | `7e191d88` | 1062 | 32 | — |
| nuo-agent | `182cd969` | 536 | 3 | — |
| nuo-server | `8133f8cb` | 1262 | 12 | 53 |
| nuo-cli | `a761bdd9` | 2414 | 1 | 6 |
| nuo-desktop | `828090f0` | 118 | 1 | 2 |

Standard nextest suites across all five repositories passed 5,502 tests in total, overlapping with scenario conformance. Also passed: 25 Python conformance tests, 14 Wire smoke checks, formatting and architecture checks across all five repositories, all-target compilation, Clippy (warnings as errors), and cross-compilation checks of `nuo-protocol` and `nuo-host` tests on Windows MSVC and macOS x86_64. Shared-library offline `cargo deny` passed, noting unused `BSL-1.0` in the license allowlist.

Commit hashes mark development baselines only; verification used local uncommitted sources. Lock-file digests and reported dependency info across all five repositories match P3-H, and Netune remains at `9be5585d`.

## Next Steps

P4-A should add standalone plugin evidence for general conversation `conversation`: install a standalone provider, verify multi-turn streaming deltas, cancellation, post-restart session inspection, and rejection of new requests after revocation on a real host, and raise the minimum level requirement from L2 to L3 once the new evidence passes end to end.

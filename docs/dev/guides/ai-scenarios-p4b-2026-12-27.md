# AI Scenarios P4-B · Scheduled Monitoring Acceptance

2026-12-27 16:22:55 (SGT) · Linux x86_64 · [Previous round](ai-scenarios-p4a-2026-12-27.md) · [Next: Deep Research Acceptance](ai-scenarios-p4c-2026-12-27.md)

**Scheduled monitoring `monitoring` advanced from L2 to L3.** This round passed all 227 checks and 20 minimum level requirements. All 222 check results from P4-A remained passing, with 1 new role admission check and 4 standalone plugin process tests added. Across 25 scenarios, 15 reached L3 and 10 reached L2.

[Markdown report](../../../../nuo-lib/target/conformance/p4b-20261227T082138Z/report.md) · [JSON report](../../../../nuo-lib/target/conformance/p4b-20261227T082138Z/report.json) · [Monitoring example](../../../../nuo-lib/examples/monitoring/README.md) · [Schedules and budgets](../../../../nuo-server/docs/how-to/scout-patrols.md)

## Trying It Out

[release-patrol](../../../../nuo-lib/examples/monitoring/plugin.toml) provides read-only `observer` and `reviewer` roles. Activate both members per the [installation steps](../../../../nuo-lib/examples/monitoring/README.md#install-and-activate-roles). Retrieve runtime IDs from `plugin list --json` by matching package name, installed digest, and member name. The schedule references those IDs and an existing developer session. Installing the package itself neither creates a schedule nor grants spawn permissions.

Verify roles, session, and budget with a [paused schedule](../../../../nuo-lib/examples/monitoring/README.md#pause-before-enabling) first. After enabling, run:

```sh
nuo-server schedule show release-check
nuo-server schedule inbox
```

Observers check the compiler and toolchain respectively, while the reviewer checks stale evidence and summarizes. The example runs every 60 seconds with at most 4 attempts per cycle and 7 total; the next cycle requires at least 3 remaining attempts. A single attempt may involve multiple model requests. Running manually against real models may incur charges.

Separately verified on a temporary `--zero-tcp` instance with the raw example config and loopback service that `paused` triggers zero dispatches, and enabling completes two initial checks plus one summary. `next_due` stays unchanged across restart, and revoking spawn permission moves the schedule to `blocked` with cumulative attempts remaining at 3.

## Two Revocation Paths

| Goal | Action and effect |
| --- | --- |
| Stop the entire patrol schedule | Set `enabled = false` to pause the schedule. Removing any required role from `[collaboration].spawn` also halts dispatch, affecting all schedules that depend on it. On reload, the server cancels in-flight tasks, and enabled schedules report `blocked`. Restoring grants does not re-send already settled attempts. |
| Block one plugin role from future patrol tasks | Run `nuo-server plugin revoke agent RUNTIME_ID`. That role shows `revoked`, while other roles keep their permissions. If a schedule attempts to dispatch synthesis, the host rejects it before calling the model, records `report_failed`, and consumes one attempt. Re-verify the package and run `nuo-server plugin approve agent RUNTIME_ID` to restore the confined role. |

Before this fix, a confined role still showed `not_required` after revocation succeeded. The [admission check](../../../../nuo-server/crates/nuo-plugin-host/src/roles.rs) now prioritizes explicit denial. [Offline dispatch](../../../../nuo-server/crates/nuo-plugin-host/src/lifecycle.rs) and same-ID package replacements preserve denial records. Re-approving a confined role clears the denial and restores `not_required` without granting elevated privileges. Uninstalling the role clears the decision for that ID. Re-verify runtime IDs when activating a different revision.

Revocation cannot retract already-sent data, and revoking one role does not interrupt another role's requests. Foreground role [confined execution rules](../../../../nuo-server/docs/how-to/role-plugins.md#3-using-and-approving-role-plugins) remain unchanged; this round's conformance covers scheduled patrol dispatch.

## Conformance Evidence

The [process tests](../../../../nuo-server/tests/e2e/schedules/monitoring.rs) start from an empty instance and install both roles through the real CLI and daemon. The loopback service records requests to verify role instructions, tool lists, evidence markers, and request counts, ensuring private messages from the parent session are never leaked.

| Check | Pass criteria |
| --- | --- |
| Cross-cycle review | Cycle 1 completes 3 attempts. After restart on the same clock, neither observer mentions an older item, yet the host still dispatches an independent review and summary. Ends on attempt 7, retaining both old and new evidence alongside Cycle 1's report; both notifications can be acknowledged independently. |
| Crash recovery | Terminates the test instance while one initial check has settled and the other has not yet replied. After restart, the settled receipt stays intact, the unfinished request is marked `interrupted` with incomplete usage, and only one summary request is sent. |
| Schedule revocation | Removes spawn permission for only the reviewer; waiting observer requests disconnect and record `cancelled`. Restoring permission summarizes only evidence already received. |
| Role revocation | Revokes the reviewer before both initial checks finish. The cached role is rejected at dispatch time; the loopback service receives neither review requests nor investigation results. Remains denied after restart; re-approval clears the denial. |

The [conformance catalog](../../../../nuo-lib/conformance/catalog.json) requires 2 contract, 6 runtime, and 4 standalone plugin checks passing in the same run. [Missing-evidence tests](../../../../nuo-lib/conformance/test_conformance.py) confirm L3 is withheld if any standalone plugin test is missing or fails.

This run used synthetic release notes and deterministic replies. Roles neither read the workspace nor fetch URLs. External release feeds, commercial model quality, real billing, and native Windows or macOS environments were not verified; L4 is not granted.

## Rerunning and development baseline

[Server CI](../../../../nuo-server/.github/workflows/ci.yml) raised its minimum floor to `monitoring=L3`. Only local verification ran for this round; the standalone rerun below passed all 121 server checks.

```sh
cd "$RUNNUO_WORKSPACE/nuo-lib"
python3 -B -m unittest discover -s conformance
python3 -B -m conformance --suite server --require monitoring=L3
```

See the [conformance guide](../../../../nuo-lib/conformance/README.md) for full-combination commands and dependencies. Reports live in the build directory and must be regenerated after cleaning. Sibling Optics is at 0.0.129 while Desktop's lock file pins 0.0.128; this round reused the [temporary config from P3-I](ai-scenarios-p3i-2026-12-27.md#rerunning-and-development-baseline), bind-mounting a config copy pointing to `v0.0.128` (`f455935c`) sources and native build outputs solely for Desktop Cargo processes. Original configs, sibling Optics, lock files, and Netune pins were untouched.

| Workspace | Baseline | Unit | Integration | Process |
| --- | --- | ---: | ---: | ---: |
| nuo-lib | `7e191d88` | 1062 | 32 | — |
| nuo-agent | `182cd969` | 536 | 3 | — |
| nuo-server | `8133f8cb` | 1265 | 12 | 53 |
| nuo-cli | `a761bdd9` | 2414 | 1 | 7 |
| nuo-desktop | `828090f0` | 118 | 1 | 2 |

Standard nextest suites across all five repositories passed 5,506 tests in total, overlapping with scenario conformance. Also passed: 27 Python conformance tests, 14 Wire smoke checks, formatting and architecture checks across all five repositories, all-target compilation, Clippy (warnings as errors), CLI build check with default features disabled, and cross-compilation checks of `nuo-protocol` and `nuo-host` tests on Windows MSVC and macOS x86_64. Shared-library offline `cargo deny` passed, noting unused `BSL-1.0` in the license allowlist. Disabling default CLI features noted unused `fastrand` and `toml` dependencies.

Commit hashes mark development baselines only; conformance included local uncommitted sources. Five-repository baselines and dependency info in the report match P4-A.

## Next Steps

P4-C should advance deep research `research`: have standalone installed investigation roles process conflicting sources in parallel, verify citations via a reviewer backed by real read receipts, and confirm unverifiable stale evidence is never promoted as a fresh finding.

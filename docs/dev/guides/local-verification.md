# Local Verification (`nuo-cli`)

Everything needed to build, run, and verify `nuo-cli` from a source checkout:
the inner loop, the isolated dev sandbox, the offline UI gallery, and the test
tiers.

---

## 1. Inner Loop

```bash
cargo check --workspace --all-targets
cargo run --bin nuo
```

Before committing:

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

### Install from a checkout

```bash
./scripts/dev/build-and-install.sh            # dev_fast profile (default)
./scripts/dev/build-and-install.sh --release  # shipping profile
./scripts/dev/build-and-install.sh --no-build
./scripts/dev/uninstall.sh
```

The script owns only the CLI binary in `${PREFIX:-$HOME/.local}/bin/nuo`; it
does not orchestrate other repositories. Both install and uninstall refuse to
run while `NUO_HOME` is set, because they manage the real per-user installation
rather than an isolated sandbox.

`dev_fast` is incremental, parallel, and LTO-free, so a one-file edit rebuilds
in seconds instead of the ~90s a `--release` rebuild costs; use `--release`
only when timing the shipped binary.

Build metadata (git sha, dirty flag, build time) is stamped by `build.rs`,
which reruns only when the commit (`HEAD`/ref/`packed-refs`) or the package
sources change. It never watches `.git/index` and runs git with
`GIT_OPTIONAL_LOCKS=0`, so ordinary git commands — `status`, `diff`, `add`,
editor integrations — and the build itself cannot turn into a full rebuild. A
no-change `cargo build`/`cargo run` is a cache hit (~0.2s). Run
`./scripts/dev/check-build-cache.sh --profile dev_fast --bin nuo` to verify
there are no phantom rebuilds.

For faster local linking, copy `.cargo/config.toml.example` to
`.cargo/config.toml` (git-ignored) to enable `mold`. Avoid enabling `sccache`
alongside incremental dev builds (`dev`, `dev_fast`, `test`).

---

## 2. Isolated Dev Sandbox

`NUO_HOME` is the instance selector: when set, every app keeps
`{config,data,state,cache,instance}` under `<NUO_HOME>/<app>/`, and the server
discovery record lives at `<NUO_HOME>/nuo-server/instance/server.json`.

`nuo` also auto-isolates development invocations (`src/dev_env.rs`):

- `NUO_DEV=1`, a `cargo run` environment, a debug build, or an executable inside
  a Cargo `target/` tree enters a checkout-scoped dev sandbox under the platform
  state directory (`nuo-dev/<checkout>-<sha8>`).
- An explicit absolute `NUO_HOME` always wins over the automatic path.
- `NUO_DEV=0` or `NUO_NO_DEV=1` opts out; installed release binaries otherwise
  target the production instance.
- The sandbox never spawns a server and never runs Cargo. `nuo status --diagnostic`
  reports the active posture.

Auto-isolation only moves the CLI's own state. To run against a local server,
start `nuo-server` with the same explicit `NUO_HOME`:

```bash
# Shared explicit sandbox
NUO_HOME=/tmp/nuo-sandbox cargo run --bin nuo
cargo run --bin nuo -- status --check --json

# Or explicit HTTP/WebSocket endpoint
cargo run --bin nuo -- --remote http://127.0.0.1:9800 --token <token>
```

Read-only commands (`status`, `thread ls`) never activate or spawn a server.

---

## 3. UI Scene Gallery and Snapshots

`examples/scene_gallery` renders the production TUI scenes (`fleet`, `overlays`,
`settings`, `telemetry`, `transcript`) deterministically without a live server
or model provider:

```bash
cargo run --example scene_gallery
cargo run --example scene_gallery -- --dump --plain --scene all
cargo run --example scene_gallery -- --dump --ink --theme all --scene all
```

Component and shell rendering snapshots live beside the code
(`src/shell/snapshot_tests`, `src/shell/question_model/snapshots`). Regenerate
baselines after an intentional visual change:

```bash
INSTA_UPDATE=always cargo test -p nuo-cli --lib shell::snapshot_tests
```

The transport tests also exercise a hand-framed Wire peer over
`tokio::io::duplex` and a local WebSocket test server, so protocol handling can
be verified without daemon binaries. The
[e2e Wire fixture](../../../tests/e2e/wire_fixture.rs) goes one step further: it
serves a private `server.json` and Unix socket inside a disposable `NUO_HOME`
and runs the real `nuo` binary against it for `status --check --json`,
`status --json`, `thread ls --json` and a `--headless --json` turn. That is the
UI/CLI acceptance path when no `nuo-server` is running.

---

## 4. Test Tiers

Use the smallest test that reproduces the behavior. Keep implementation checks
beside the code under `#[cfg(test)]`. Use one `tests/integration/main.rs` entry
per package for public API interactions. Put real process scenarios under
`tests/e2e/main.rs` in packages that ship binaries. Keep helpers local until
multiple suites actually share them.

The [integration suite](../../../tests/integration/main.rs) verifies durable
viewport state through the public client library. The
[E2E suite](../../../tests/e2e/main.rs) invokes the client and uninstall script in
isolated homes. Run the separate [Wire test](../../../README.md#wire-integration-test)
for live local and remote attachment.

Install `cargo-nextest` and run from this repository. The
[profiles](../../../.config/nextest.toml) isolate each test in a separate process,
bound its runtime and disable retries. A test must pass alone, without relying
on another test's initialization. Use disposable storage and private endpoints.
Keep user credentials and live services out of automated runs.

```sh
cargo nextest run --locked --workspace --profile unit
cargo nextest run --locked --workspace --profile integration
cargo nextest run --locked --workspace --profile e2e
cargo test --locked --workspace --doc
cargo test --locked -p nuo-cli --no-default-features
```

Build external prerequisites before starting a suite. Test functions must not
invoke Cargo. Document the command for every gated test and keep its invocation
in the owning workflow.

---

## 5. Crate Boundaries

- `crates/nuo-ui-primitives` — domain-agnostic, zero-IO terminal primitives and
  themes on `graticule-canvas`.
- `crates/nuo-view` — pure, zero-IO agent presentation projections
  (`f(Props, State, Theme) -> Frame`).
- `src/` — `nuo` binary, CLI parser, headless runner, and interactive TUI shell.
- `nuo-protocol` and `nuo-host` from `nuo-lib` supply Wire contracts and host
  capabilities. The terminal connection lives in `src/transport`.

## Linked development checkout

Keep machine-specific paths in `.cargo/config.toml` in the linked
worktree. The shared `.cargo/local.toml.example` is a setup template.
When upgrading, preserve any edits to the old template in the ignored
copy before pulling. Check `git check-ignore -v .cargo/config.toml`
and review `git diff --cached -- .cargo Cargo.lock` before promoting changes
to `main`.

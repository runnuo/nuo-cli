# Local Development (`nuo-cli`)

How to build, run, and iterate on `nuo-cli` from source.

---

## 1. Inner Loop

```bash
cargo check --workspace --all-targets
cargo run --bin nuo
```

Before committing:

```bash
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

---

## 2. Connecting to a Local Dev Server

Start `nuo-server` from its checkout (either default dev sandbox or shared `NUO_HOME`), then launch `nuo-cli` pointed at the same `NUO_HOME` or remote endpoint:

```bash
# Shared explicit sandbox
NUO_HOME=/tmp/nuo-dev cargo run --bin nuo

# Or explicit HTTP/WebSocket endpoint
cargo run --bin nuo -- --remote http://127.0.0.1:9800 --token <token>
```

---

## 3. UI Scene Gallery

`crates/nuo-cli/examples/scene_gallery` renders production TUI scenes (`fleet`, `overlays`, `settings`, `telemetry`, `transcript`) deterministically without needing a live server or model provider:

```bash
cargo run --example scene_gallery
```

---

## 4. Crate Boundaries

- `crates/nuo-ui-primitives` — domain-agnostic, zero-IO terminal primitives and themes on `graticule-canvas`.
- `crates/nuo-view` — pure, zero-IO agent presentation projections (`f(Props, State, Theme) -> Frame`).
- `crates/nuo-cli` — `nuo` binary, CLI parser, Wire transport client, and interactive TUI shell.
- `crates/nuo-protocol` / `crates/nuo-tool` / `crates/nuo-host` / `crates/nuo-inference-wire` — client-side wire framing, display vocabulary, and OS helpers.

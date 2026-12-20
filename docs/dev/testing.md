# Testing `nuo-cli`

Use the smallest test that reproduces the behavior. Keep implementation checks beside the code under `#[cfg(test)]`. Use one `tests/integration/main.rs` entry per package for public API interactions. Put real process scenarios under `tests/e2e/main.rs` in packages that ship binaries. Keep helpers local until multiple suites actually share them.

The [integration suite](../../tests/integration/main.rs) verifies durable viewport state through the public client library. The [E2E suite](../../tests/e2e/main.rs) invokes the client and uninstall script in isolated homes. Run the separate [Wire test](../../README.md#wire-integration-test) for live local and remote attachment.

## Local checks

Install `cargo-nextest` and run from this repository. The [profiles](../../.config/nextest.toml) isolate each test in a separate process, bound its runtime and disable retries. A test must pass alone, without relying on another test's initialization. Use disposable storage and private endpoints. Keep user credentials and live services out of automated runs.

```sh
cargo nextest run --locked --workspace --profile unit
cargo nextest run --locked --workspace --profile integration
cargo nextest run --locked --workspace --profile e2e
cargo test --locked --workspace --doc
```

Build external prerequisites before starting a suite. Test functions must not invoke Cargo. Document the command for every gated test and keep its invocation in the owning workflow.

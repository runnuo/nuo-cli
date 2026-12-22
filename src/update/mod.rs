//! Self-update facade for the `nuo` CLI binary.
//!
//! All manifest validation, HTTPS transport, SHA-256 verification, ownership
//! classification, and atomic replacement live in [`nuo_host::update`]. This
//! module binds [`Component::Cli`] to the CLI's version and user-facing
//! output. The host supervisor owns `nuo-server` upgrades (`ADR-0001`).

pub mod check;

pub use nuo_host::update::{InstallOutcome, UpdateAction, install, manifest};

use nuo_host::update::{self, UpdateTarget, manifest::Component};

/// Run a `nuo update` action.
pub async fn run(action: UpdateAction) -> Result<(), Box<dyn std::error::Error>> {
    match action {
        UpdateAction::Check => run_check().await,
        UpdateAction::Install { version } => install_cli(version.as_deref()).await,
    }
}

/// Run a `nuo update` install from inside a live TUI (`/update`).
pub async fn run_without_activation(
    version: Option<String>,
) -> Result<InstallOutcome, Box<dyn std::error::Error>> {
    let target = UpdateTarget::for_component(Component::Cli, env!("CARGO_PKG_VERSION"));
    let outcome = update::install_release(&target, version.as_deref()).await?;
    Ok(outcome)
}

async fn run_check() -> Result<(), Box<dyn std::error::Error>> {
    let target = UpdateTarget::for_component(Component::Cli, env!("CARGO_PKG_VERSION"));
    let outcome = update::check_latest(&target).await?;

    // Refresh the rate-limited check cache so `nuo status` and TUI reflect
    // this explicit check immediately without waiting 24h.
    let cache_path = nuo_host::paths::for_app(nuo_host::paths::CLI_APP_NAME).update_check_file();
    check::store(
        &cache_path,
        &check::CheckRecord {
            checked_at: nuo_host::update::check::now_secs(),
            latest: outcome.latest.clone(),
            protocol: outcome.latest_protocol,
            current: outcome.current.clone(),
        },
    );

    if outcome.update_available {
        println!(
            "nuo {} is available (installed: {})",
            outcome.latest, outcome.current
        );
        if outcome.protocol_changed {
            println!(
                "  note: Wire protocol changes from {} to {}; update `nuo-server` together",
                nuo_protocol::PROTOCOL_VERSION,
                outcome.latest_protocol
            );
        }
        println!("  run `nuo update` to install it");
    } else {
        println!("nuo {} is up to date", outcome.current);
    }

    // Passive, read-only check against any locally advertised `nuo-server`
    // (`ADR-0001`: never spawns or probes).
    if let Some(disc) = nuo_host::discovery::read()
        && update::is_newer(&outcome.latest, &disc.version)
    {
        let proto_note = if disc.protocol != outcome.latest_protocol {
            format!("; Wire {} -> {}", disc.protocol, outcome.latest_protocol)
        } else {
            String::new()
        };
        println!(
            "nuo-server {} is available (local server: {}{}); run `nuo-server update` on this host",
            outcome.latest, disc.version, proto_note
        );
    }

    Ok(())
}

async fn install_cli(version: Option<&str>) -> Result<(), Box<dyn std::error::Error>> {
    let target = UpdateTarget::for_component(Component::Cli, env!("CARGO_PKG_VERSION"));
    let outcome = update::install_release(&target, version).await?;
    if outcome.already_current {
        println!(
            "nuo {} is already installed; nothing to do",
            outcome.installed
        );
    } else if outcome.protocol_changed {
        println!(
            "  note: Wire protocol changed ({} -> {}); update your server host (`nuo-server update`)",
            nuo_protocol::PROTOCOL_VERSION,
            outcome.protocol
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use nuo_host::update::{fetch_manifest, get_bounded};

    #[tokio::test]
    async fn every_redirect_must_pass_the_transport_check() {
        let mut server = mockito::Server::new_async().await;
        let mock = server
            .mock("GET", "/start")
            .with_status(302)
            .with_header("location", "http://example.invalid/asset")
            .create_async()
            .await;
        let result = get_bounded(
            &format!("{}/start", server.url()),
            Duration::from_secs(5),
            64,
            env!("CARGO_PKG_VERSION"),
        )
        .await;
        assert!(result.unwrap_err().contains("updates require HTTPS"));
        mock.assert_async().await;
    }

    #[tokio::test]
    async fn redirect_cycles_have_a_bounded_request_count() {
        let mut server = mockito::Server::new_async().await;
        let url = format!("{}/loop", server.url());
        let mock = server
            .mock("GET", "/loop")
            .with_status(307)
            .with_header("location", &url)
            .expect(5)
            .create_async()
            .await;
        let error = get_bounded(&url, Duration::from_secs(5), 64, env!("CARGO_PKG_VERSION"))
            .await
            .unwrap_err();
        assert!(error.contains("NET-E-REDIRECT-LIMIT"), "{error}");
        mock.assert_async().await;
    }

    #[tokio::test]
    async fn an_oversized_response_is_refused_before_it_is_buffered() {
        let mut server = mockito::Server::new_async().await;
        let _mock = server
            .mock("GET", "/big")
            .with_status(200)
            .with_body(vec![b'x'; 4096])
            .create_async()
            .await;
        let error = get_bounded(
            &format!("{}/big", server.url()),
            Duration::from_secs(10),
            1024,
            env!("CARGO_PKG_VERSION"),
        )
        .await
        .unwrap_err();
        assert!(
            error.contains("byte limit") || error.contains("max_body_bytes"),
            "got: {error}"
        );
    }

    #[tokio::test]
    async fn a_manifest_is_fetched_and_validated_over_the_owned_egress() {
        let mut server = mockito::Server::new_async().await;
        let body = r#"{
            "protocol": 50,
            "version": "v0.1.0",
            "cli": {
                "x86_64-unknown-linux-gnu": {
                    "url": "https://example.test/nuo",
                    "sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
                }
            },
            "server": {
                "x86_64-unknown-linux-gnu": {
                    "url": "https://example.test/nuo-server",
                    "sha256": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
                }
            }
        }"#;
        let mock = server
            .mock("GET", "/nuo-release-manifest.json")
            .with_status(200)
            .with_body(body)
            .create_async()
            .await;

        let manifest = fetch_manifest(
            &format!("{}/nuo-release-manifest.json", server.url()),
            env!("CARGO_PKG_VERSION"),
        )
        .await
        .expect("a well-formed manifest must fetch");
        assert_eq!(manifest.version_trimmed(), "0.1.0");
        mock.assert_async().await;
    }

    #[tokio::test]
    async fn a_manifest_without_a_digest_never_yields_a_usable_release() {
        let mut server = mockito::Server::new_async().await;
        let body = r#"{"protocol":50,"version":"0.1.0","cli":{"t":{"url":"https://example.test/nuo","sha256":"short"}}}"#;
        let _mock = server
            .mock("GET", "/m.json")
            .with_status(200)
            .with_body(body)
            .create_async()
            .await;

        let error = fetch_manifest(
            &format!("{}/m.json", server.url()),
            env!("CARGO_PKG_VERSION"),
        )
        .await
        .unwrap_err();
        assert!(error.contains("SHA-256"), "got: {error}");
    }

    #[tokio::test]
    async fn a_http_error_is_reported_rather_than_installed_from() {
        let mut server = mockito::Server::new_async().await;
        let _mock = server
            .mock("GET", "/m.json")
            .with_status(404)
            .create_async()
            .await;
        let error = fetch_manifest(
            &format!("{}/m.json", server.url()),
            env!("CARGO_PKG_VERSION"),
        )
        .await
        .unwrap_err();
        assert!(error.contains("404"), "got: {error}");
    }
}

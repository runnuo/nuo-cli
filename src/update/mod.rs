//! Verify and install only the client image. The host manages server upgrades.

pub mod check;
pub mod install;
pub mod manifest;

use std::time::Duration;

use install::{InstallOwner, Phase};
use manifest::{ReleaseArtifact, ReleaseManifest};

/// What the user asked `nuo update` to do.
#[derive(Debug, Clone, PartialEq)]
pub enum UpdateAction {
    /// Check, download, verify, install, and install the client.
    Install { version: Option<String> },
    /// Report whether a newer release exists without touching disk.
    Check,
}

/// The largest artifact this client will buffer. A Nuo release binary is tens
/// of megabytes; a manifest that points at gigabytes is a mistake or an attack,
/// and either way it is not something to load into memory.
pub const MAX_ARTIFACT_BYTES: usize = 256 * 1024 * 1024;

/// Deadline for a manifest fetch.
const MANIFEST_TIMEOUT: Duration = Duration::from_secs(20);

/// Deadline for an artifact download.
const ARTIFACT_TIMEOUT: Duration = Duration::from_secs(300);

/// Run a `nuo update` action.
pub async fn run(action: UpdateAction) -> Result<(), Box<dyn std::error::Error>> {
    match action {
        UpdateAction::Check => run_check().await,
        UpdateAction::Install { version } => install(version.as_deref()).await,
    }
}

/// Run a `nuo update` install from inside a live TUI (`/update`).
pub async fn run_without_activation(
    version: Option<String>,
) -> Result<(), Box<dyn std::error::Error>> {
    install(version.as_deref()).await
}

async fn run_check() -> Result<(), Box<dyn std::error::Error>> {
    let manifest = fetch_manifest(manifest::ReleaseManifest::endpoint().as_str()).await?;
    let latest = manifest.version_trimmed().to_string();
    let current = env!("CARGO_PKG_VERSION").to_string();

    if is_newer(&latest, &current) {
        println!("nuo {latest} is available (installed: {current})");
        println!("  run `nuo update` to install it");
    } else {
        println!("nuo {current} is up to date");
    }
    Ok(())
}

async fn install(version: Option<&str>) -> Result<(), Box<dyn std::error::Error>> {
    // One updater at a time (`[INV-UPD-04]`). The lock is advisory and dies with
    // the process, so a crashed run never wedges the next one.
    let lock_path = nuo_host::paths::for_app(nuo_host::paths::CLI_APP_NAME).update_lock_file();
    let _guard = nuo_host::lock::ProcessLock::acquire(&lock_path)
        .map_err(|error| format!("another nuo update appears to be running: {error}"))?;

    let image = install::current_image()?;
    install::sweep_old_images(&image);

    let owner = install::classify_install(&image);
    if !owner.is_self_managed() {
        return Err(refusal_message(owner, &image).into());
    }

    // Resolve the target release: an explicit version wins over `latest`, and
    // both come from the same verified pipeline so a rollback is not a special
    // case.
    let manifest_url = match version {
        Some(version) => {
            semver::Version::parse(version.trim().trim_start_matches('v'))?;
            version_manifest_url(version)
        }
        None => ReleaseManifest::endpoint(),
    };
    let manifest = fetch_manifest(&manifest_url).await?;

    let target_version = match version {
        Some(requested) => {
            let requested = requested.trim().trim_start_matches('v');
            if manifest.version_trimmed() != requested {
                return Err(format!(
                    "release manifest at {manifest_url} describes {}, not {requested}",
                    manifest.version_trimmed()
                )
                .into());
            }
            requested.to_string()
        }
        None => manifest.version_trimmed().to_string(),
    };

    let current = env!("CARGO_PKG_VERSION");
    if version.is_none() && target_version != current && !is_newer(&target_version, current) {
        return Err("refusing automatic downgrade; specify a version explicitly".into());
    }
    if target_version == current {
        println!("nuo {current} is already installed; nothing to do");
        return Ok(());
    }

    let triple = manifest::host_target_triple()?;
    let artifact = manifest.artifact_for(triple).ok_or_else(|| {
        format!(
            "release {target_version} publishes no artifact for {triple}; \
             supported targets are: {}",
            manifest
                .artifacts
                .keys()
                .cloned()
                .collect::<Vec<_>>()
                .join(", ")
        )
    })?;

    eprintln!("nuo: {current} -> {target_version} ({triple})");

    // ── Phase 1: Staged ────────────────────────────────────────────────────
    let bytes = fetch_artifact(artifact).await?;
    install::verify(artifact, &bytes)?;
    let staged = install::stage(&image, &target_version, &bytes)?;
    report(Phase::Staged, &target_version, &image);

    // ── Phase 2: Installed ─────────────────────────────────────────────────
    install::commit(&staged)?;
    report(Phase::Installed, &target_version, &image);

    Ok(())
}

/// The manifest URL for one explicit version.
///
/// Derived from the `latest` URL so a mirror override (`NUO_UPDATE_MANIFEST_URL`)
/// keeps working for pinned installs and rollbacks: only the version segment
/// changes.
fn version_manifest_url(version: &str) -> String {
    let version = version.trim().trim_start_matches('v');
    let latest = ReleaseManifest::endpoint();
    latest.replace("/latest/download/", &format!("/download/v{version}/"))
}

fn report(phase: Phase, version: &str, image: &std::path::Path) {
    match phase {
        Phase::Staged => {
            eprintln!("nuo: staged {version} (checksum verified, target untouched)");
        }
        Phase::Installed => {
            eprintln!("nuo: installed {version} -> {}", image.display());
        }
    }
}

fn refusal_message(owner: InstallOwner, image: &std::path::Path) -> String {
    format!(
        "this nuo is managed by {} ({}), so `nuo update` will not overwrite it.\n  \
         • upgrade with: {}\n  \
         • install a self-managed copy instead: see the README's install section",
        owner.as_str(),
        image.display(),
        owner.upgrade_hint()
    )
}

/// Whether `candidate` is strictly newer than `installed`, by SemVer.
///
/// Unparseable versions fall back to inequality: a build that cannot state what
/// it is should not be told it is current.
fn is_newer(candidate: &str, installed: &str) -> bool {
    match (
        semver::Version::parse(candidate.trim().trim_start_matches('v')),
        semver::Version::parse(installed.trim().trim_start_matches('v')),
    ) {
        (Ok(candidate), Ok(installed)) => candidate > installed,
        _ => candidate.trim() != installed.trim(),
    }
}

/// Fetch and validate the release manifest.
async fn fetch_manifest(url: &str) -> Result<ReleaseManifest, String> {
    let bytes = get(url, MANIFEST_TIMEOUT, 4 * 1024 * 1024).await?;
    ReleaseManifest::parse(&bytes)
}

/// Download the artifact and refuse an oversized response.
async fn fetch_artifact(artifact: &ReleaseArtifact) -> Result<Vec<u8>, String> {
    let bytes = get(&artifact.url, ARTIFACT_TIMEOUT, MAX_ARTIFACT_BYTES).await?;
    if bytes.is_empty() {
        return Err(format!(
            "downloaded an empty artifact from {}",
            artifact.url
        ));
    }
    Ok(bytes)
}

// Netune follows redirects inside Client::request. Check each destination
// before DNS or connection establishment. Each fetch owns a fresh pool.
struct UpdateConnector(netune::TlsRouterConnector<netune::TcpConnector>);

impl netune::Connector for UpdateConnector {
    async fn connect(
        &self,
        target: &netune::Target,
        recorder: &netune::TraceCollector,
    ) -> Result<netune::Established, netune::NetError> {
        if target.tls_server_name().is_none()
            && !(cfg!(test) && target.authority.starts_with("127.0.0.1:"))
        {
            return Err(netune::NetError::Security("updates require HTTPS".into()));
        }
        self.0.connect(target, recorder).await
    }
}

/// A bounded GET over the owned transport (`[INV-UPD-02]`).
async fn get(url: &str, timeout: Duration, limit: usize) -> Result<Vec<u8>, String> {
    let mut config = netune::ClientConfig::default()
        .with_max_redirects(4)
        .with_user_agent(format!("nuo/{} (+self-update)", env!("CARGO_PKG_VERSION")));
    config.limits.max_body_bytes = limit as u64;
    let connector = UpdateConnector(netune::TlsRouterConnector::platform_default(
        netune::TcpConnector::default(),
    ));
    let client = netune::Client::new(connector, netune::Pool::default(), config);
    let fetch = async {
        let (target, path) =
            netune::Target::from_url(url).map_err(|_| "invalid update URL".to_string())?;
        let head = netune::RequestHead::new(netune::Method::GET, path);
        let mut response = client.request(&target, head, None).await.map_err(|error| {
            format!(
                "{} [{} trace {}]",
                error,
                error.diagnostic().code,
                error.trace().meta.id
            )
        })?;
        if !response.head.status.is_success() {
            return Err(format!("HTTP {}", response.head.status));
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response
            .body
            .next_chunk()
            .await
            .map_err(|e| e.to_string())?
        {
            if chunk.len() > limit - bytes.len() {
                return Err(format!("response exceeded {limit} byte limit"));
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(bytes)
    };
    tokio::time::timeout(timeout, fetch)
        .await
        .map_err(|_| "update request timed out".to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn every_redirect_must_pass_the_transport_check() {
        let mut server = mockito::Server::new_async().await;
        let mock = server
            .mock("GET", "/start")
            .with_status(302)
            .with_header("location", "http://example.invalid/asset")
            .create_async()
            .await;
        let result = get(
            &format!("{}/start", server.url()),
            Duration::from_secs(5),
            64,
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
        let error = get(&url, Duration::from_secs(5), 64).await.unwrap_err();
        assert!(error.contains("NET-E-REDIRECT-LIMIT"), "{error}");
        mock.assert_async().await;
    }

    #[tokio::test]
    async fn a_manifest_is_fetched_and_validated_over_the_owned_egress() {
        let mut server = mockito::Server::new_async().await;
        let body = r#"{"protocol":49,"version":"v0.0.109","artifacts":{"x86_64-unknown-linux-gnu":{"url":"https://example.test/nuo","sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}}}"#;
        let mock = server
            .mock("GET", "/nuo-release-manifest.json")
            .with_status(200)
            .with_body(body)
            .create_async()
            .await;

        let manifest = fetch_manifest(&format!("{}/nuo-release-manifest.json", server.url()))
            .await
            .expect("a well-formed manifest must fetch");
        assert_eq!(manifest.version_trimmed(), "0.0.109");
        mock.assert_async().await;
    }

    #[tokio::test]
    async fn a_manifest_without_a_digest_never_yields_a_usable_release() {
        let mut server = mockito::Server::new_async().await;
        let body = r#"{"protocol":49,"version":"0.0.109","artifacts":{"t":{"url":"https://example.test/nuo","sha256":"short"}}}"#;
        let _mock = server
            .mock("GET", "/m.json")
            .with_status(200)
            .with_body(body)
            .create_async()
            .await;

        let error = fetch_manifest(&format!("{}/m.json", server.url()))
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
        let error = fetch_manifest(&format!("{}/m.json", server.url()))
            .await
            .unwrap_err();
        assert!(error.contains("404"), "got: {error}");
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
        let error = get(
            &format!("{}/big", server.url()),
            Duration::from_secs(10),
            1024,
        )
        .await
        .unwrap_err();
        assert!(
            error.contains("byte limit") || error.contains("max_body_bytes"),
            "got: {error}"
        );
    }

    #[test]
    fn version_comparison_uses_semver_and_is_never_optimistic() {
        assert!(is_newer("0.0.109", "0.0.108"));
        assert!(is_newer("v0.1.0", "0.0.108"));
        assert!(!is_newer("0.0.108", "0.0.108"));
        assert!(!is_newer("0.0.107", "0.0.108"));
        // Unparseable versions fall back to inequality.
        assert!(is_newer("nightly", "0.0.108"));
        assert!(!is_newer(" 0.0.108 ", "0.0.108"));
    }

    #[test]
    fn an_explicit_version_keeps_the_manifest_host() {
        // `latest` in the default URL is replaced by the pinned tag.
        let url = version_manifest_url("v0.0.109");
        assert!(url.contains("/releases/download/v0.0.109/"));
        assert!(!url.contains("/latest/"));
        assert!(url.ends_with(manifest::MANIFEST_ASSET));

        // A pinned request for the latest version is a no-op rewrite rather
        // than a different host.
        assert!(version_manifest_url("0.0.109").ends_with(manifest::MANIFEST_ASSET));
    }

    #[test]
    fn a_refusal_always_names_the_owning_manager_and_its_command() {
        let message = refusal_message(
            InstallOwner::Homebrew,
            std::path::Path::new("/opt/homebrew/bin/nuo"),
        );
        assert!(message.contains("Homebrew"));
        assert!(message.contains("brew upgrade nuo"));
        assert!(message.contains("/opt/homebrew/bin/nuo"));
    }
}

//! Rate-limited background release check (`[INV-UPD-07]`).
//!
//! An interactive client asks "is there a newer Nuo?" at most once a day, off
//! the critical path, and caches both the latest version and Wire protocol
//! number. The cached record lets the CLI surface update notices for both
//! itself and any connected `nuo-server` without the server ever phoning home.

use std::path::Path;

pub use nuo_host::update::check::{CHECK_INTERVAL, CheckRecord, DISABLE_ENV, load, store};

/// Whether this process should perform a background check at all.
///
/// Disabled in dev sandboxes (`[INV-DEV-03]`), when the user opted out, and
/// when stdout is not a terminal (headless runs and CI).
pub fn enabled() -> bool {
    if std::env::var_os(DISABLE_ENV).is_some() {
        return false;
    }
    if crate::dev_env::is_active() {
        return false;
    }
    use std::io::IsTerminal;
    std::io::stdout().is_terminal()
}

/// Spawn a background check if one is due.
///
/// Returns the cached record immediately when present so the caller can render
/// update notices without waiting on the network.
pub fn spawn(cache_path: &Path) -> Option<CheckRecord> {
    let cached = load(cache_path);
    if !enabled() {
        return cached;
    }
    let now = nuo_host::update::check::now_secs();
    if cached.as_ref().is_some_and(|record| record.is_fresh(now)) {
        return cached;
    }

    let path = cache_path.to_path_buf();
    tokio::spawn(async move {
        let manifest_url = nuo_host::update::manifest::ReleaseManifest::endpoint();
        let Ok(manifest) =
            nuo_host::update::fetch_manifest(&manifest_url, env!("CARGO_PKG_VERSION")).await
        else {
            // No news is not an error: offline and unpublished are the same
            // outcome for a courtesy check.
            return;
        };
        let record = CheckRecord {
            checked_at: nuo_host::update::check::now_secs(),
            latest: manifest.version_trimmed().to_string(),
            protocol: manifest.protocol,
            current: env!("CARGO_PKG_VERSION").to_string(),
        };
        store(&path, &record);
    });

    cached
}

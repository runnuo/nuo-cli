//! Compile-time build metadata for the `nuo` client binary.
//!
//! [`PKG_VERSION`] stays pure SemVer for machine comparisons (self-update,
//! user-agent). [`BUILD_VERSION`] adds git revision, dirty flag, UTC build
//! timestamp, and Cargo profile for human diagnostics.

/// Pure Cargo package SemVer (e.g. `0.0.1`).
pub const PKG_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Human-readable build version (e.g. `0.0.1 (a1b2c3d-dirty 2026-12-06T05:54:27Z release)`).
pub const BUILD_VERSION: &str = env!("NUO_BUILD_VERSION");

/// Short git commit hash, or `"unknown"` when built outside a git checkout.
pub const GIT_SHA: &str = env!("NUO_GIT_SHA");

/// Whether tracked files had uncommitted modifications when the compiled
/// sources were stamped.
pub const GIT_DIRTY: bool = matches!(env!("NUO_GIT_DIRTY").as_bytes(), b"true");

/// Build timestamp in RFC 3339 UTC format. Stamped together with
/// [`GIT_DIRTY`], so it refreshes on the builds that recompile sources or
/// move `HEAD`, not on cache hits.
pub const BUILD_TIME: &str = env!("NUO_BUILD_TIME");

/// Cargo build profile (e.g. `debug`, `release`).
pub const BUILD_PROFILE: &str = env!("NUO_BUILD_PROFILE");

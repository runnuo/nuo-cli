//! Embed git revision, dirty status, build timestamp, and profile into the
//! `nuo` binary so development installs can always be distinguished even when
//! `CARGO_PKG_VERSION` has not changed.
//!
//! # Rerun contract
//!
//! Cargo reruns this script — and therefore recompiles every unit of the
//! package — whenever a watched path changes, so the watched set is limited to
//! inputs whose change actually changes the embedded metadata:
//!
//! * the commit: `HEAD`, the ref it points at, and `packed-refs`;
//! * the package sources, so `NUO_GIT_DIRTY` and `NUO_BUILD_TIME` refresh on
//!   the builds that compile something new anyway;
//! * this script and the two timestamp environment overrides.
//!
//! `.git/index` is deliberately **not** watched. Git rewrites the index as a
//! side effect of ordinary commands (`status`, `add`, `checkout`, editor
//! integrations), and cargo snapshots watched mtimes *before* running this
//! script, so watching the index turns every git command — including the
//! `git status` below — into a full package recompile. For the same reason
//! every git invocation here runs with `GIT_OPTIONAL_LOCKS=0`: the build never
//! writes into `.git/` and therefore can never dirty its own inputs.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

/// Source trees whose edits must refresh the embedded dirty/timestamp stamp.
/// Each one is also a build input of this package, so watching them never
/// causes a rebuild that the edit would not have caused anyway.
const SOURCE_DIRS: &[&str] = &["src", "crates/nuo-view/src", "crates/nuo-ui-primitives/src"];

fn main() {
    println!("cargo:rerun-if-env-changed=NUO_BUILD_TIME");
    println!("cargo:rerun-if-env-changed=SOURCE_DATE_EPOCH");
    println!("cargo:rerun-if-changed=build.rs");

    for dir in SOURCE_DIRS {
        if Path::new(dir).is_dir() {
            println!("cargo:rerun-if-changed={dir}");
        }
    }
    emit_git_rerun_hints();

    let pkg_version = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".to_string());
    let profile = std::env::var("PROFILE").unwrap_or_else(|_| "unknown".to_string());
    let build_time = resolve_build_time();
    let (git_sha, git_dirty) = resolve_git_info();

    let build_version = format_build_version(
        &pkg_version,
        git_sha.as_deref(),
        git_dirty,
        &build_time,
        &profile,
    );

    println!(
        "cargo:rustc-env=NUO_GIT_SHA={}",
        git_sha.as_deref().unwrap_or("unknown")
    );
    println!("cargo:rustc-env=NUO_GIT_DIRTY={git_dirty}");
    println!("cargo:rustc-env=NUO_BUILD_TIME={build_time}");
    println!("cargo:rustc-env=NUO_BUILD_PROFILE={profile}");
    println!("cargo:rustc-env=NUO_BUILD_VERSION={build_version}");
}

fn format_build_version(
    pkg_version: &str,
    git_sha: Option<&str>,
    git_dirty: bool,
    build_time: &str,
    profile: &str,
) -> String {
    match git_sha {
        Some(sha) if git_dirty => format!("{pkg_version} ({sha}-dirty {build_time} {profile})"),
        Some(sha) => format!("{pkg_version} ({sha} {build_time} {profile})"),
        None => format!("{pkg_version} ({build_time} {profile})"),
    }
}

fn emit_git_rerun_hints() {
    let Some(git_dir) = git_path(&["rev-parse", "--git-dir"]) else {
        return;
    };
    // Linked worktrees keep HEAD per worktree but share refs and `packed-refs`
    // through the common dir.
    let common_dir =
        git_path(&["rev-parse", "--git-common-dir"]).unwrap_or_else(|| git_dir.clone());

    let head = git_dir.join("HEAD");
    if head.exists() {
        println!("cargo:rerun-if-changed={}", head.display());
        if let Ok(head_contents) = std::fs::read_to_string(&head)
            && let Some(ref_path) = head_contents.trim().strip_prefix("ref: ")
        {
            let ref_path = ref_path.trim();
            for root in [&git_dir, &common_dir] {
                let target = root.join(ref_path);
                if target.exists() {
                    println!("cargo:rerun-if-changed={}", target.display());
                }
            }
        }
    }

    // A ref that is packed lives in `packed-refs`; committing updates that file
    // instead of creating the loose ref, so it is an input as well.
    let packed = common_dir.join("packed-refs");
    if packed.exists() {
        println!("cargo:rerun-if-changed={}", packed.display());
    }
}

fn resolve_git_info() -> (Option<String>, bool) {
    let sha = git_stdout(&["rev-parse", "--short=7", "HEAD"]);
    if sha.is_none() {
        return (None, false);
    }
    let dirty = git_stdout(&["status", "--porcelain", "--untracked-files=no"])
        .is_some_and(|out| !out.is_empty());
    (sha, dirty)
}

/// Resolve a git-relative path against this package's directory.
fn git_path(args: &[&str]) -> Option<PathBuf> {
    let path = PathBuf::from(git_stdout(args)?);
    if path.is_absolute() {
        Some(path)
    } else {
        Some(manifest_dir()?.join(path))
    }
}

fn manifest_dir() -> Option<PathBuf> {
    std::env::var_os("CARGO_MANIFEST_DIR").map(PathBuf::from)
}

fn git_stdout(args: &[&str]) -> Option<String> {
    let mut cmd = Command::new("git");
    if let Some(dir) = manifest_dir() {
        cmd.current_dir(dir);
    }
    // Read-only git: never take the index lock or rewrite `.git/index`.
    cmd.env("GIT_OPTIONAL_LOCKS", "0").args(args);
    let output = cmd.output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn resolve_build_time() -> String {
    if let Ok(explicit) = std::env::var("NUO_BUILD_TIME") {
        let trimmed = explicit.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    if let Ok(epoch) = std::env::var("SOURCE_DATE_EPOCH")
        && let Ok(secs) = epoch.trim().parse::<u64>()
    {
        return format_utc_rfc3339(secs);
    }
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    format_utc_rfc3339(secs)
}

/// Convert a Unix timestamp (seconds since 1970-01-01T00:00:00Z) to an
/// RFC 3339 UTC string without external dependencies.
fn format_utc_rfc3339(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let hour = rem / 3_600;
    let minute = (rem % 3_600) / 60;
    let second = rem % 60;

    // Howard Hinnant's civil_from_days algorithm.
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };

    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

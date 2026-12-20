//! Embed git revision, dirty status, build timestamp, and profile into the
//! `nuo` binary so development installs can always be distinguished even when
//! `CARGO_PKG_VERSION` has not changed.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

fn main() {
    println!("cargo:rerun-if-env-changed=NUO_BUILD_TIME");
    println!("cargo:rerun-if-env-changed=SOURCE_DATE_EPOCH");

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
    let Some(git_dir) = git_stdout(&["rev-parse", "--git-dir"]).map(PathBuf::from) else {
        return;
    };
    let git_dir = if git_dir.is_absolute() {
        git_dir
    } else if let Ok(manifest_dir) = std::env::var("CARGO_MANIFEST_DIR") {
        PathBuf::from(manifest_dir).join(git_dir)
    } else {
        git_dir
    };

    let head = git_dir.join("HEAD");
    if head.exists() {
        println!("cargo:rerun-if-changed={}", head.display());
        if let Ok(head_contents) = std::fs::read_to_string(&head)
            && let Some(ref_path) = head_contents.trim().strip_prefix("ref: ")
        {
            let target = git_dir.join(ref_path.trim());
            if target.exists() {
                println!("cargo:rerun-if-changed={}", target.display());
            }
        }
    }

    let index = git_dir.join("index");
    if index.exists() {
        println!("cargo:rerun-if-changed={}", index.display());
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

fn git_stdout(args: &[&str]) -> Option<String> {
    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").ok();
    let mut cmd = Command::new("git");
    if let Some(dir) = manifest_dir.as_deref() {
        cmd.current_dir(Path::new(dir));
    }
    let output = cmd.args(args).output().ok()?;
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

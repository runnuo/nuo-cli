//! Durable JSONL notice journal (`notices.jsonl`).
//!
//! Decouples the interactive in-memory inbox (`SurfaceLog(SurfaceId::NOTICES)`)
//! from forensic history (ADR-0005): dismissing or clearing notices in the UI
//! frees the inbox without destroying the durable audit trail on disk.
//!
//! - Lives in the client's XDG state log directory alongside `client.log`.
//! - Append-only JSONL, rotated once it reaches [`MAX_JOURNAL_BYTES`]
//!   (`notices.jsonl` → `notices.jsonl.1`).
//! - Fails soft: a disk I/O failure never interrupts the TUI or drops a notice
//!   from the in-memory inbox.
//! - Readable on demand (`read_recent`) so the Notice Center can toggle into a
//!   read-only `history` view that survives `clear` and CLI restarts.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use nuo_view::model::document::NoticeSeverity;
use nuo_view::model::log::{LineStatus, NoticeOrigin, SurfaceLine};
use serde::{Deserialize, Serialize};

/// Rotate `notices.jsonl` → `notices.jsonl.1` once it reaches 2 MiB.
const MAX_JOURNAL_BYTES: u64 = 2 * 1024 * 1024;

/// Maximum number of recent journal entries loaded into the UI history view.
pub(crate) const HISTORY_VIEW_LIMIT: usize = 256;

/// File name inside the client log directory.
const JOURNAL_FILE_NAME: &str = "notices.jsonl";

#[derive(Debug, Serialize)]
struct JournalRecord<'a> {
    ts_ms: u64,
    severity: &'static str,
    topic: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    thread_id: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    origin: Option<&'a str>,
    title: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    detail: Option<&'a str>,
}

#[derive(Debug, Deserialize)]
struct StoredJournalRecord {
    ts_ms: u64,
    severity: String,
    topic: String,
    #[serde(default)]
    thread_id: Option<String>,
    #[serde(default)]
    origin: Option<String>,
    title: String,
    #[serde(default)]
    detail: Option<String>,
}

impl StoredJournalRecord {
    fn into_surface_line(self) -> SurfaceLine {
        let status = match self.severity.as_str() {
            "error" => LineStatus::Failed,
            "warning" => LineStatus::Warn,
            "ok" => LineStatus::Ok,
            _ => LineStatus::Info,
        };
        let mut line =
            SurfaceLine::disclosure(status, self.title, self.ts_ms).with_label(self.topic);
        if let Some(detail) = self.detail.filter(|d| !d.trim().is_empty()) {
            line = line.with_detail(detail);
        }
        if let Some(label) = self.origin.filter(|o| !o.trim().is_empty()) {
            line = line.with_origin(NoticeOrigin {
                thread_id: self.thread_id,
                label,
            });
        } else if let Some(tid) = self.thread_id.filter(|t| !t.trim().is_empty()) {
            let short: String = tid.chars().take(8).collect();
            line = line.with_origin(NoticeOrigin::thread(tid, short));
        }
        line
    }
}

/// Default on-disk path for the client's notice journal.
pub(crate) fn default_journal_path() -> PathBuf {
    nuo_host::paths::for_app(nuo_host::paths::CLI_APP_NAME)
        .log_dir()
        .join(JOURNAL_FILE_NAME)
}

/// Display path of the durable notice journal for diagnostic copy headers.
pub(crate) fn journal_path_for_report() -> Option<String> {
    if cfg!(test) {
        return None;
    }
    Some(default_journal_path().display().to_string())
}

/// Append one notice record to the default journal path.
///
/// Under `cfg(test)` this is a no-op so unit tests never pollute the developer's
/// XDG state directory; tests exercise [`append_to_path`] directly in a tempdir.
pub(crate) fn append(
    at_ms: u64,
    severity: NoticeSeverity,
    topic: &str,
    origin: Option<&NoticeOrigin>,
    title: &str,
    detail: Option<&str>,
) {
    if cfg!(test) {
        return;
    }
    let path = default_journal_path();
    let _ = append_to_path(&path, at_ms, severity, topic, origin, title, detail);
}

/// Read up to `limit` most recent records from the default durable journal,
/// returned in append order (oldest first, matching `SurfaceLog::lines`).
pub(crate) fn read_recent(limit: usize) -> Vec<SurfaceLine> {
    if cfg!(test) {
        return Vec::new();
    }
    read_recent_from_path(&default_journal_path(), limit)
}

/// Read up to `limit` most recent records from `path` (plus its `.1` rotated
/// predecessor if present), ignoring corrupt/partial lines and returning them
/// in chronological append order (oldest first).
pub(crate) fn read_recent_from_path(path: &Path, limit: usize) -> Vec<SurfaceLine> {
    if limit == 0 {
        return Vec::new();
    }
    let mut all: Vec<SurfaceLine> = Vec::new();
    for candidate in [rotated_path(path), path.to_path_buf()] {
        let Ok(raw) = fs::read_to_string(&candidate) else {
            continue;
        };
        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Ok(rec) = serde_json::from_str::<StoredJournalRecord>(trimmed) {
                all.push(rec.into_surface_line());
            }
        }
    }
    if all.len() > limit {
        all.drain(..all.len() - limit);
    }
    all
}

/// Append one notice record to `path`, rotating at [`MAX_JOURNAL_BYTES`].
pub(crate) fn append_to_path(
    path: &Path,
    at_ms: u64,
    severity: NoticeSeverity,
    topic: &str,
    origin: Option<&NoticeOrigin>,
    title: &str,
    detail: Option<&str>,
) -> std::io::Result<()> {
    append_to_path_with_limit(
        path,
        MAX_JOURNAL_BYTES,
        at_ms,
        severity,
        topic,
        origin,
        title,
        detail,
    )
}

#[allow(clippy::too_many_arguments)]
fn append_to_path_with_limit(
    path: &Path,
    max_bytes: u64,
    at_ms: u64,
    severity: NoticeSeverity,
    topic: &str,
    origin: Option<&NoticeOrigin>,
    title: &str,
    detail: Option<&str>,
) -> std::io::Result<()> {
    if title.trim().is_empty() {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    if let Ok(meta) = fs::metadata(path)
        && meta.len() >= max_bytes
    {
        let rotated = rotated_path(path);
        let _ = fs::rename(path, rotated);
    }

    let record = JournalRecord {
        ts_ms: at_ms,
        severity: match severity {
            NoticeSeverity::Info => "info",
            NoticeSeverity::Warning => "warning",
            NoticeSeverity::Error => "error",
        },
        topic,
        thread_id: origin.and_then(|o| o.thread_id.as_deref()),
        origin: origin.map(|o| o.label.as_str()),
        title,
        detail: detail.filter(|d| !d.trim().is_empty()),
    };

    let mut line = serde_json::to_string(&record)
        .map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidData, err))?;
    line.push('\n');

    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    file.write_all(line.as_bytes())
}

fn rotated_path(path: &Path) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(".1");
    PathBuf::from(os)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appends_valid_jsonl_with_origin_and_detail() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("notices.jsonl");
        let origin = NoticeOrigin::thread("sess-123", "fix-auth");

        append_to_path(
            &path,
            1_700_000_000_000,
            NoticeSeverity::Warning,
            "retry",
            Some(&origin),
            "retry 1 of 3 — provider: timeout",
            Some("HTTP 504"),
        )
        .expect("append");

        let loaded = read_recent_from_path(&path, 10);
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].at_ms, 1_700_000_000_000);
        assert_eq!(loaded[0].status, LineStatus::Warn);
        assert_eq!(loaded[0].label.as_deref(), Some("retry"));
        assert_eq!(loaded[0].origin, Some(origin));
        assert_eq!(loaded[0].text, "retry 1 of 3 — provider: timeout");
        assert_eq!(loaded[0].detail.as_deref(), Some("HTTP 504"));
    }

    #[test]
    fn rotates_and_reads_across_rotated_backup_respecting_limit() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("notices.jsonl");

        append_to_path_with_limit(
            &path,
            64,
            1,
            NoticeSeverity::Error,
            "link",
            None,
            "first long fault message that exceeds sixty four bytes easily",
            None,
        )
        .expect("first");
        append_to_path_with_limit(
            &path,
            64,
            2,
            NoticeSeverity::Error,
            "link",
            None,
            "second fault after rotation",
            None,
        )
        .expect("second");

        let backup = rotated_path(&path);
        assert!(backup.exists(), "rotated backup should exist");

        let all = read_recent_from_path(&path, 10);
        assert_eq!(all.len(), 2);
        assert_eq!(
            all[0].text,
            "first long fault message that exceeds sixty four bytes easily"
        );
        assert_eq!(all[1].text, "second fault after rotation");

        let capped = read_recent_from_path(&path, 1);
        assert_eq!(capped.len(), 1);
        assert_eq!(capped[0].text, "second fault after rotation");
    }

    #[test]
    fn corrupt_lines_are_skipped_without_failing_read() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("notices.jsonl");
        fs::write(
            &path,
            "not valid json\n{\"ts_ms\":42,\"severity\":\"error\",\"topic\":\"link\",\"title\":\"ok\"}\n",
        )
        .expect("write");

        let loaded = read_recent_from_path(&path, 10);
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].text, "ok");
    }
}

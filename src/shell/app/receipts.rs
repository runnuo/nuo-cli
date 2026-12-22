//! The client's notice log: every disclosure the shell surfaced, retained
//! after its bubble fades ( `[INV-LAYER-03]`).
//!
//! # Why the log is the destination and the bubble is the exception
//!
//! A bubble is the client's *interruption* channel, not its record. It is
//! painted for a second or two and then dropped, and the shell has exactly one
//! bubble slot — so a second fault arriving 400ms after the first *erases* the
//! first. A user who looked down at the keyboard, or who was reading the
//! transcript while a "could not reach the backend" flashed past, has lost the
//! message entirely, and the message is the thing they needed to copy.
//!
//! So residency is inverted here: **the log is the home, and the bubble is a
//! pointer to it.** Every disclosure is appended to the notice log first; the
//! bubble then says where the rest went (`Ctrl-o`) so the interruption is never
//! a dead end, and the log's unread count keeps a badge lit until the user
//! actually looks.
//!
//! # One registry, one answer
//!
//! The log itself is an ordinary [`SurfaceLog`] in `App::logs`, addressed by
//! [`SurfaceId::NOTICES`] — the same tier, the same cap, the same residency
//! contract as any other surface's receipts. This module adds no
//! storage of its own: it is the *typed vocabulary* the shell speaks when it
//! records a disclosure, so a caller cannot invent a second place to put one.
//!
//! # What this log is not
//!
//! It is not a log *file* — the rolling client log holds the full history, and
//! every diagnostic record names its path. It is not persisted, never enters the
//! model window, and never participates in compaction, search or export
//! (`[INV-LAYER-03]`). It dies with the process, which is the correct lifetime
//! for "what did this client tell me while I was not looking".

use nuo_view::model::document::NoticeSeverity;
use nuo_view::model::log::{LineStatus, NoticeOrigin, SurfaceId, SurfaceLine, SurfaceLog};

use crate::shell::app::App;

/// How many notices are retained.
///
/// Larger than the eight-entry receipt window it replaces because the log is now
/// a reading surface rather than a last-resort recovery affordance: the viewer
/// scrolls, so the cap bounds memory, not comprehension.
pub(crate) const CAPACITY: usize = 128;

/// Record one disclosure plus its structured detail and optional origin.
///
/// Consecutive unresolved `retry` notices from the same thread coalesce into
/// the existing inbox entry so a retry sequence does not flood the inbox.
pub(crate) fn record_with_origin(
    log: &mut SurfaceLog,
    severity: NoticeSeverity,
    topic: impl Into<String>,
    message: impl Into<String>,
    detail: Option<String>,
    origin: Option<NoticeOrigin>,
    at_ms: u64,
) -> Option<&SurfaceLine> {
    let message = message.into();
    if message.trim().is_empty() {
        return None;
    }
    let topic = topic.into();
    let mut line =
        SurfaceLine::disclosure(LineStatus::from_notice_severity(severity), message, at_ms)
            .with_label(topic.clone());
    if let Some(detail) = detail.filter(|d| !d.trim().is_empty()) {
        line = line.with_detail(detail);
    }
    let thread_id = origin.as_ref().and_then(|o| o.thread_id.clone());
    if let Some(origin) = origin {
        line = line.with_origin(origin);
    }
    if topic == "retry" {
        log.coalesce_or_push(
            |existing| {
                existing.label.as_deref() == Some("retry")
                    && existing
                        .origin
                        .as_ref()
                        .and_then(|o| o.thread_id.as_deref())
                        == thread_id.as_deref()
            },
            line,
        );
    } else {
        log.push(line);
    }
    log.lines().back()
}

/// Record one disclosure without origin attribution (convenience wrapper).
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn record(
    log: &mut SurfaceLog,
    severity: NoticeSeverity,
    topic: impl Into<String>,
    message: impl Into<String>,
    detail: Option<String>,
    at_ms: u64,
) -> Option<&SurfaceLine> {
    record_with_origin(log, severity, topic, message, detail, None, at_ms)
}

/// The retained notices as one paste-ready block.
///
/// Rendered through the same diagnostic shape as a transcript entry
/// (`model::diagnostic`): a header naming what this is, then the notices
/// verbatim, one per line, severity-tagged and time-stamped. A user pasting this
/// into a report has the sequence — including errors that never had a transcript
/// row at all.
pub(crate) fn render_lines(
    lines: &[SurfaceLine],
    thread_id: Option<&str>,
    log_path: Option<&str>,
    journal_path: Option<&str>,
    time_format: &nuo_ui_primitives::time::TimeFormat,
) -> Option<String> {
    if lines.is_empty() {
        return None;
    }
    let mut header = String::from("[nuo diagnostic] kind=notices");
    if let Some(thread) = thread_id.filter(|t| !t.is_empty()) {
        header.push_str(&format!(" thread={thread}"));
    }
    header.push_str(&format!(" count={}", lines.len()));
    if let Some(log) = log_path.filter(|p| !p.is_empty()) {
        header.push_str(&format!(" log=\"{log}\""));
    }
    if let Some(journal) = journal_path.filter(|p| !p.is_empty()) {
        header.push_str(&format!(" journal=\"{journal}\""));
    }
    let mut body = String::new();
    for line in lines {
        if !body.is_empty() {
            body.push('\n');
        }
        let tag = severity_tag(line.status);
        let time = time_format.label(line.at_ms);
        let origin_suffix = line
            .origin
            .as_ref()
            .map(|o| format!(" ({})", o.label))
            .unwrap_or_default();
        match line.label.as_deref() {
            Some(topic) => body.push_str(&format!(
                "[{tag}] {time} {topic}{origin_suffix}: {}",
                line.text
            )),
            None => body.push_str(&format!("[{tag}] {time}{origin_suffix} {}", line.text)),
        }
    }
    Some(format!("{header}\n\n{body}"))
}

/// Render a single focused notice (including its full technical `detail` body)
/// as a paste-ready diagnostic block.
pub(crate) fn render_single(
    line: &SurfaceLine,
    log_path: Option<&str>,
    journal_path: Option<&str>,
    time_format: &nuo_ui_primitives::time::TimeFormat,
) -> String {
    let tag = severity_tag(line.status);
    let topic = line.label.as_deref().unwrap_or("system");
    let time = time_format.label(line.at_ms);
    let mut header =
        format!("[nuo diagnostic] kind=notice severity={tag} topic={topic} time={time}");
    if let Some(ref origin) = line.origin {
        if let Some(ref tid) = origin.thread_id {
            header.push_str(&format!(" thread={tid}"));
        }
        header.push_str(&format!(" origin=\"{}\"", origin.label));
    }
    if line.count > 1 {
        header.push_str(&format!(" count={}", line.count));
    }
    if line.resolved {
        header.push_str(" resolved=true");
    }
    if let Some(log) = log_path.filter(|p| !p.is_empty()) {
        header.push_str(&format!(" log=\"{log}\""));
    }
    if let Some(journal) = journal_path.filter(|p| !p.is_empty()) {
        header.push_str(&format!(" journal=\"{journal}\""));
    }
    match line.detail.as_deref().filter(|d| !d.trim().is_empty()) {
        Some(detail) => format!("{header}\n\n{}\n\n{detail}", line.text),
        None => format!("{header}\n\n{}", line.text),
    }
}

fn severity_tag(status: LineStatus) -> &'static str {
    match status {
        LineStatus::Failed => "error",
        LineStatus::Warn => "warning",
        LineStatus::Ok => "ok",
        LineStatus::Info => "info",
    }
}

#[cfg(test)]
fn render(
    log: &SurfaceLog,
    thread_id: Option<&str>,
    log_path: Option<&str>,
    time_format: &nuo_ui_primitives::time::TimeFormat,
) -> Option<String> {
    let slice: Vec<SurfaceLine> = log.lines().iter().cloned().collect();
    render_lines(&slice, thread_id, log_path, None, time_format)
}

impl App {
    /// The notice log's surface id — the one address every reader and writer
    /// agrees on.
    pub(crate) const fn notice_surface() -> SurfaceId {
        SurfaceId::NOTICES
    }

    /// The notice log, created with [`CAPACITY`] on first use.
    ///
    /// The default `SurfaceLog` cap (256) is tuned for a dialog's working
    /// receipts; the notice log is the client's whole disclosure history, so it
    /// states its own bound at creation (`entry_with_cap`) rather than
    /// inheriting one.
    pub(crate) fn notice_log(&mut self) -> &mut SurfaceLog {
        self.viewport
            .logs
            .entry_with_cap(Self::notice_surface(), CAPACITY)
    }

    /// The retained notices, oldest first.
    pub(crate) fn notice_lines(&self) -> &std::collections::VecDeque<SurfaceLine> {
        static EMPTY: std::collections::VecDeque<SurfaceLine> = std::collections::VecDeque::new();
        self.viewport
            .logs
            .get(Self::notice_surface())
            .map_or(&EMPTY, |log| log.lines())
    }

    /// How many notices are retained.
    pub(crate) fn notice_count(&self) -> usize {
        self.viewport
            .logs
            .get(Self::notice_surface())
            .map_or(0, SurfaceLog::len)
    }

    /// Whether anything is retained at all (the viewer/copy verbs need a
    /// non-empty log to act on).
    pub(crate) fn has_notices(&self) -> bool {
        self.notice_count() > 0
    }

    /// How many notices arrived since the viewer last acknowledged the log.
    pub(crate) fn unread_notices(&self) -> usize {
        self.viewport
            .logs
            .get(Self::notice_surface())
            .map_or(0, SurfaceLog::unread)
    }

    /// Whether an unread notice is a fault — the badge's only trigger.
    pub(crate) fn has_unread_notice_fault(&self) -> bool {
        self.viewport
            .logs
            .get(Self::notice_surface())
            .is_some_and(SurfaceLog::has_unread_fault)
    }

    /// Whether the log holds any fault at all.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn has_notice_fault(&self) -> bool {
        self.viewport
            .logs
            .get(Self::notice_surface())
            .is_some_and(SurfaceLog::has_fault)
    }

    /// Acknowledge everything retained: the viewer was opened.
    pub(crate) fn mark_notices_read(&mut self) {
        self.viewport.logs.entry(Self::notice_surface()).mark_read();
    }

    /// Dismiss a single notice by its append-order index (`0` = oldest).
    ///
    /// Only removes from the in-memory inbox; the durable JSONL journal is
    /// immutable.
    pub(crate) fn dismiss_notice_at(&mut self, log_index: usize) -> bool {
        let Some(log) = self.viewport.logs.get_mut(Self::notice_surface()) else {
            return false;
        };
        log.remove(log_index).is_some()
    }

    /// Mark active retry notices for `thread_id` as resolved once the thread's
    /// round settles cleanly.
    pub(crate) fn resolve_thread_retry_notices(&mut self, thread_id: &str) -> usize {
        let Some(log) = self.viewport.logs.get_mut(Self::notice_surface()) else {
            return 0;
        };
        log.resolve_matching(|line| {
            line.label.as_deref() == Some("retry")
                && line.origin.as_ref().and_then(|o| o.thread_id.as_deref()) == Some(thread_id)
        })
    }

    /// Mark active server-link faults as resolved once the wire link is
    /// re-established.
    pub(crate) fn resolve_link_notices(&mut self) -> usize {
        let Some(log) = self.viewport.logs.get_mut(Self::notice_surface()) else {
            return 0;
        };
        log.resolve_matching(|line| line.label.as_deref() == Some("link") && line.status.is_fault())
    }

    /// Forget every retained notice in the in-memory inbox (the viewer's clear
    /// verb). The durable JSONL journal is untouched.
    pub(crate) fn clear_notices(&mut self) {
        self.viewport.logs.entry(Self::notice_surface()).clear();
        *self
            .surfaces
            .surfaces
            .dlg_mut::<crate::shell::surfaces::NoticesDialog>() = Default::default();
    }

    /// The retained notices as a paste-ready diagnostic block.
    pub(crate) fn render_notices(&self, thread_id: Option<&str>) -> Option<String> {
        let log_path = crate::shell::copy::client_log_path_for_report();
        let journal_path = crate::shell::app::notice_journal::journal_path_for_report();
        let log = self.viewport.logs.get(Self::notice_surface())?;
        let slice: Vec<SurfaceLine> = log.lines().iter().cloned().collect();
        render_lines(
            &slice,
            thread_id,
            log_path.as_deref(),
            journal_path.as_deref(),
            &self.time_format,
        )
    }

    /// Render a single notice (including its full `detail` body) for Level 2
    /// detail-view copy.
    pub(crate) fn render_single_notice(&self, line: &SurfaceLine) -> String {
        let log_path = crate::shell::copy::client_log_path_for_report();
        let journal_path = crate::shell::app::notice_journal::journal_path_for_report();
        render_single(
            line,
            log_path.as_deref(),
            journal_path.as_deref(),
            &self.time_format,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn log() -> SurfaceLog {
        SurfaceLog::with_cap(CAPACITY)
    }

    #[test]
    fn a_recorded_notice_keeps_its_severity_topic_and_time() {
        let mut log = log();
        record(
            &mut log,
            NoticeSeverity::Error,
            "backend",
            "could not reach the backend",
            None,
            1_700_000_000_000,
        );
        assert_eq!(log.len(), 1);
        let line = log.lines().front().expect("one retained notice");
        assert_eq!(line.status, LineStatus::Failed);
        assert_eq!(line.label.as_deref(), Some("backend"));
        assert_eq!(line.text, "could not reach the backend");
        assert_eq!(line.at_ms, 1_700_000_000_000);
    }

    #[test]
    fn an_empty_message_is_not_a_notice() {
        let mut log = log();
        assert!(
            record(&mut log, NoticeSeverity::Warning, "copy", "   ", None, 0).is_none(),
            "a blank row is a row the user cannot act on"
        );
        assert!(log.is_empty());
    }

    #[test]
    fn the_window_keeps_the_newest_notices_and_evicts_the_oldest() {
        let mut log = SurfaceLog::with_cap(3);
        for i in 0..6 {
            record(
                &mut log,
                NoticeSeverity::Error,
                "t",
                format!("fault {i}"),
                None,
                i,
            );
        }
        assert_eq!(log.len(), 3);
        assert_eq!(
            log.lines().front().map(|l| l.text.as_str()),
            Some("fault 3"),
            "the oldest notices are the ones evicted"
        );
        assert_eq!(log.lines().back().map(|l| l.text.as_str()), Some("fault 5"));
    }

    #[test]
    fn an_info_notice_is_retained_but_does_not_raise_the_fault_badge() {
        let mut log = log();
        record(
            &mut log,
            NoticeSeverity::Info,
            "command",
            "delegated mode on",
            None,
            0,
        );
        assert_eq!(log.len(), 1, "an acknowledgement is still readable later");
        assert!(!log.has_unread_fault(), "but it is not news");
        assert!(!log.has_fault());
    }

    #[test]
    fn rendering_carries_a_header_and_every_notice_verbatim() {
        let mut log = log();
        record(
            &mut log,
            NoticeSeverity::Error,
            "link",
            "Failed to open link https://x.test: permission denied",
            None,
            1_700_000_000_000,
        );
        record(
            &mut log,
            NoticeSeverity::Warning,
            "copy",
            "copy failed: clipboard busy",
            None,
            1_700_000_060_000,
        );

        let rendered = render(
            &log,
            Some("01HXYZ"),
            Some("/state/log/client.log*"),
            &nuo_ui_primitives::time::TimeFormat::utc(),
        )
        .expect("non-empty log renders");
        let (header, body) = rendered.split_once("\n\n").expect("header/body");
        assert!(header.starts_with("[nuo diagnostic] kind=notices"));
        assert!(header.contains("thread=01HXYZ"));
        assert!(header.contains("count=2"));
        assert!(header.contains("log=\"/state/log/client.log*\""));
        assert!(body.contains("[error] "));
        assert!(body.contains("link: Failed to open link https://x.test: permission denied"));
        assert!(body.contains("[warning] "));
        assert!(body.contains("copy: copy failed: clipboard busy"));
        assert_eq!(body.lines().count(), 2);
        for line in body.lines() {
            // `[severity] HH:MM topic: message` — the stamp is what lets a user
            // correlate a pasted report with the rolling client log.
            let stamp = line.split_whitespace().nth(1).expect("stamp token");
            assert_eq!(stamp.len(), 5, "HH:MM stamp in {line:?}");
            assert_eq!(stamp.as_bytes()[2], b':', "HH:MM stamp in {line:?}");
        }
    }

    #[test]
    fn an_empty_log_renders_nothing() {
        assert!(
            render(
                &log(),
                None,
                None,
                &nuo_ui_primitives::time::TimeFormat::utc()
            )
            .is_none()
        );
    }

    #[test]
    fn consecutive_retries_on_same_thread_coalesce_while_distinct_threads_stay_separate() {
        let mut log = log();
        let origin_a = NoticeOrigin::thread("sess-a", "fix-auth");
        let origin_b = NoticeOrigin::thread("sess-b", "refactor");

        record_with_origin(
            &mut log,
            NoticeSeverity::Warning,
            "retry",
            "retry 1 of 3 — timeout",
            Some("err 1".into()),
            Some(origin_a.clone()),
            1000,
        );
        record_with_origin(
            &mut log,
            NoticeSeverity::Warning,
            "retry",
            "retry 1 of 3 — 503",
            Some("err b".into()),
            Some(origin_b),
            1500,
        );
        record_with_origin(
            &mut log,
            NoticeSeverity::Warning,
            "retry",
            "retry 2 of 3 — timeout",
            Some("err 2".into()),
            Some(origin_a),
            2000,
        );

        assert_eq!(
            log.len(),
            2,
            "retries on sess-a coalesce into one inbox row"
        );
        let newest = log.lines().back().expect("newest");
        assert_eq!(newest.text, "retry 2 of 3 — timeout");
        assert_eq!(newest.count, 2);
        assert_eq!(
            newest.origin.as_ref().and_then(|o| o.thread_id.as_deref()),
            Some("sess-a")
        );
    }

    #[test]
    fn resolving_a_fault_stops_counting_it_as_active_and_dismiss_removes_one_row() {
        let mut log = log();
        record_with_origin(
            &mut log,
            NoticeSeverity::Warning,
            "retry",
            "retry 1 of 3",
            None,
            Some(NoticeOrigin::thread("sess-a", "fix-auth")),
            1000,
        );
        record_with_origin(
            &mut log,
            NoticeSeverity::Error,
            "link",
            "link down",
            None,
            None,
            2000,
        );
        assert!(log.has_fault());

        let resolved = log.resolve_matching(|l| {
            l.label.as_deref() == Some("retry")
                && l.origin.as_ref().and_then(|o| o.thread_id.as_deref()) == Some("sess-a")
        });
        assert_eq!(resolved, 1);
        assert!(log.lines()[0].resolved);
        assert!(!log.lines()[0].is_active_fault());
        assert!(log.has_fault(), "unresolved link fault still active");

        // Dismiss the link fault (index 1); only the resolved retry remains.
        assert!(log.remove(1).is_some());
        assert_eq!(log.len(), 1);
        assert!(!log.has_fault(), "no active faults remain after dismiss");
    }

    #[test]
    fn render_single_includes_origin_and_full_detail_body() {
        let line = SurfaceLine::disclosure(
            LineStatus::Failed,
            "retry 2 of 3 — cc-main/deepseek: connect failed",
            1_700_000_000_000,
        )
        .with_label("retry")
        .with_origin(NoticeOrigin::thread("sess-42", "fix-auth"))
        .with_detail("Network is unreachable (os error 101)\nfull stack trace");

        let rendered = render_single(
            &line,
            Some("/state/log/client.log*"),
            Some("/state/log/notices.jsonl"),
            &nuo_ui_primitives::time::TimeFormat::utc(),
        );
        assert!(rendered.contains("kind=notice"));
        assert!(rendered.contains("topic=retry"));
        assert!(rendered.contains("thread=sess-42"));
        assert!(rendered.contains("origin=\"fix-auth\""));
        assert!(rendered.contains("journal=\"/state/log/notices.jsonl\""));
        assert!(rendered.contains("retry 2 of 3 — cc-main/deepseek: connect failed"));
        assert!(rendered.contains("Network is unreachable (os error 101)\nfull stack trace"));
    }
}

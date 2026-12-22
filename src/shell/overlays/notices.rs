//! The sovereign notice center dialog (ADR-0005).
//!
//! # Two-Level Design (aligned with `Tools`, `Connections`, and `Models`)
//!
//! - **Level 1 (Compact Inbox List, newest first)**:
//!   - Strict single-row items with full-row selection highlight (`row_style`),
//!     no left `▌` guide bar.
//!   - Aligned columns separated by `JOIN_ENUMERATE_COLS` (2 spaces):
//!     `severity_band` topic pill, optional muted origin label (thread/workspace),
//!     `End`-truncated one-line summary with optional `(×N)` coalesced count,
//!     and right-aligned `HH:MM` timestamp.
//!   - Dynamic content-sized panel height (no hardcoded 24-row void).
//!   - Filter cycling (`Tab` / `f`): `all` → `faults` → `this thread`.
//!   - Release valves: `d` dismisses the focused item, `x` clears the inbox
//!     (the durable JSONL journal on disk is never touched).
//! - **Level 2 (Drill-In Detail View, `Enter` → `Esc`)**:
//!   - Breadcrumb header `Notices › {topic}` (`breadcrumb_parts`).
//!   - Metadata row (severity band, origin, timestamp, count/resolved state),
//!     followed by the full unwrapped message and optional technical detail
//!     rendered via `render_selectable_body` (drag-selectable and scrollable).

use graticule::{Frame, Line, Modifier, Rect, Span, Style};
use unicode_width::UnicodeWidthStr;

use super::common::{one_line, truncate_ellipsis};
use crate::shell::keymap::Key;
use crate::shell::render::Theme;
use crate::shell::surfaces::{NoticesDialog, NoticesFilter, NoticesViewMode};
use nuo_ui_primitives::components::list::row_style;
use nuo_ui_primitives::design::{JOIN_ENUMERATE_COLS, MODAL_INNER_H_PADDING};
use nuo_ui_primitives::elevation::modal_frame;
use nuo_ui_primitives::primitives::{
    ContentModalSpec, FooterHint, HeaderPart, breadcrumb_parts, content_modal_area_in, keyvocab,
    modal_chrome_rows, modal_header_parts, render_modal_footer,
};
use nuo_view::components::selectable_body::{RowSegment, SelectableRow, render_selectable_body};
use nuo_view::model::layout::LayoutMap;
use nuo_view::model::log::{LineStatus, SurfaceLine};
use nuo_view::model::selection::SelectionState;

/// Compute the visible append-order indices into `lines` for `filter`, ordered
/// **newest first** (display index `0` is the newest matching notice).
pub fn visible_notice_indices<'a, I>(
    lines: I,
    filter: NoticesFilter,
    viewed_session_id: Option<&str>,
) -> Vec<usize>
where
    I: IntoIterator<Item = &'a SurfaceLine>,
    I::IntoIter: DoubleEndedIterator + ExactSizeIterator,
{
    let viewed = viewed_session_id.filter(|s| !s.is_empty());
    lines
        .into_iter()
        .enumerate()
        .rev()
        .filter(|(_, line)| match filter {
            NoticesFilter::All => true,
            NoticesFilter::Faults => line.is_active_fault(),
            NoticesFilter::CurrentThread => viewed.is_some_and(|tid| {
                line.origin.as_ref().and_then(|o| o.thread_id.as_deref()) == Some(tid)
            }),
        })
        .map(|(idx, _)| idx)
        .collect()
}

/// Draw the notice center modal dialog (Level 1 list or Level 2 detail).
#[allow(clippy::too_many_arguments)]
pub fn draw_notices_modal(
    frame: &mut Frame,
    area: Rect,
    inbox_lines: &[SurfaceLine],
    viewed_session_id: Option<&str>,
    dialog: &mut NoticesDialog,
    theme: &Theme,
    time_format: &nuo_ui_primitives::time::TimeFormat,
    selection: &SelectionState,
    layout_map: &mut LayoutMap,
) -> Rect {
    let geometry = ContentModalSpec::TOOLS;
    let is_journal = dialog.mode == NoticesViewMode::Journal;
    let owned_journal = if is_journal {
        Some(dialog.journal_cache.clone())
    } else {
        None
    };
    let lines: &[SurfaceLine] = match owned_journal.as_deref() {
        Some(journal) => journal,
        None => inbox_lines,
    };
    let visible = visible_notice_indices(lines.iter(), dialog.filter, viewed_session_id);

    // Clamp cursor into bounds; exit detail if the visible list is empty.
    if visible.is_empty() {
        dialog.index = 0;
        dialog.detail = false;
        dialog.detail_scroll = 0;
    } else if dialog.index >= visible.len() {
        dialog.index = visible.len().saturating_sub(1);
    }

    // Probe panel width (width depends only on `area` and `geometry`, not height).
    let probe = content_modal_area_in(area, geometry, 12);
    let body_width = (probe.width as usize)
        .saturating_sub(2 * MODAL_INNER_H_PADDING as usize)
        .max(16);

    if dialog.detail
        && let Some(&log_idx) = visible.get(dialog.index)
        && let Some(notice) = lines.get(log_idx)
    {
        return draw_notice_detail(
            frame,
            area,
            geometry,
            body_width,
            notice,
            dialog,
            theme,
            time_format,
            selection,
            layout_map,
        );
    }

    draw_notice_list(
        frame,
        area,
        geometry,
        body_width,
        lines,
        &visible,
        dialog,
        theme,
        time_format,
        selection,
        layout_map,
    )
}

#[allow(clippy::too_many_arguments)]
fn draw_notice_list(
    frame: &mut Frame,
    area: Rect,
    geometry: ContentModalSpec,
    body_width: usize,
    lines: &[SurfaceLine],
    visible: &[usize],
    dialog: &mut NoticesDialog,
    theme: &Theme,
    time_format: &nuo_ui_primitives::time::TimeFormat,
    selection: &SelectionState,
    layout_map: &mut LayoutMap,
) -> Rect {
    let mut rows: Vec<SelectableRow> = Vec::new();
    let mut selected_row_idx: Option<usize> = None;

    if visible.is_empty() {
        let is_journal = dialog.mode == NoticesViewMode::Journal;
        let (headline, subline) = if lines.is_empty() {
            if is_journal {
                (
                    "No persisted notices in journal.",
                    "Press h to return to the live inbox.",
                )
            } else {
                (
                    "No operational notices recorded.",
                    "Warnings, retries, and errors land here automatically.",
                )
            }
        } else {
            (
                match dialog.filter {
                    NoticesFilter::Faults => "No active faults in this view.",
                    NoticesFilter::CurrentThread => "No notices for this thread.",
                    NoticesFilter::All => "No operational notices recorded.",
                },
                "Press Tab to switch filter.",
            )
        };
        rows.push(SelectableRow::from_line(Line::from(Span::styled(
            format!("  {headline}"),
            Style::default()
                .fg(theme.muted())
                .add_modifier(Modifier::BOLD),
        ))));
        rows.push(SelectableRow::from_line(Line::from(Span::styled(
            format!("  {subline}"),
            Style::default().fg(theme.dim()),
        ))));
    } else {
        const GUTTER_W: usize = 2;
        let gap = " ".repeat(JOIN_ENUMERATE_COLS);

        // Compute aligned topic pill width across visible rows.
        let pill_col = visible
            .iter()
            .filter_map(|&idx| lines.get(idx))
            .map(|n| topic_pill_text(n, theme).width())
            .max()
            .unwrap_or(6)
            .clamp(6, 16);

        // Optional origin column: shown only when at least one visible notice
        // carries an origin and the viewport has room for a readable summary.
        let max_origin = visible
            .iter()
            .filter_map(|&idx| lines.get(idx))
            .filter_map(|n| n.origin.as_ref())
            .map(|o| o.label.width())
            .max()
            .unwrap_or(0);
        let origin_col = if max_origin > 0 && body_width >= 48 {
            max_origin.clamp(6, 14)
        } else {
            0
        };

        let time_col = 5usize; // HH:MM
        let fixed_w = GUTTER_W
            + pill_col
            + JOIN_ENUMERATE_COLS
            + if origin_col > 0 {
                origin_col + JOIN_ENUMERATE_COLS
            } else {
                0
            }
            + JOIN_ENUMERATE_COLS
            + time_col;
        let summary_budget = body_width.saturating_sub(fixed_w).max(8);

        for (display_idx, &log_idx) in visible.iter().enumerate() {
            let Some(notice) = lines.get(log_idx) else {
                continue;
            };
            let is_sel = dialog.index == display_idx;
            if is_sel {
                selected_row_idx = Some(rows.len());
            }

            let style = row_style(is_sel, theme);
            let reverse_non_chromatic = is_sel && !theme.elevation.is_chromatic();

            let mut bg_st = Style::default().bg(style.bg);
            let mut fg_st = Style::default()
                .bg(style.bg)
                .fg(if notice.resolved && !is_sel {
                    theme.dim()
                } else {
                    style.fg
                });
            let mut dim_st = Style::default().bg(style.bg).fg(style.dim);
            if reverse_non_chromatic {
                bg_st = bg_st.add_modifier(Modifier::REVERSE);
                fg_st = fg_st.add_modifier(Modifier::REVERSE | Modifier::BOLD);
                dim_st = dim_st.add_modifier(Modifier::REVERSE);
            } else if is_sel {
                fg_st = fg_st.add_modifier(Modifier::BOLD);
            }

            // Severity band for the topic pill (dimmed when resolved).
            let pill_raw = topic_pill_text(notice, theme);
            let pill_pad = pill_col.saturating_sub(pill_raw.width());
            let pill_st = if reverse_non_chromatic {
                Style::default()
                    .bg(style.bg)
                    .fg(style.fg)
                    .add_modifier(Modifier::REVERSE | Modifier::BOLD)
            } else if notice.resolved {
                Style::default().bg(style.bg).fg(theme.dim())
            } else {
                let band = notice_severity_band(notice, theme);
                Style::default()
                    .fg(band.fg)
                    .bg(band.bg)
                    .add_modifier(Modifier::BOLD)
            };

            let mut summary = one_line(&notice.text);
            if notice.count > 1 {
                summary.push_str(&format!(" (×{})", notice.count));
            }
            if notice.resolved {
                summary.push_str(" (resolved)");
            }
            let summary = truncate_ellipsis(&summary, summary_budget);
            let time = time_format.label(notice.at_ms);

            let mut spans: Vec<Span<'static>> = vec![
                Span::styled(" ".repeat(GUTTER_W), bg_st),
                Span::styled(pill_raw, pill_st),
            ];
            if pill_pad > 0 {
                spans.push(Span::styled(" ".repeat(pill_pad), bg_st));
            }
            spans.push(Span::styled(gap.clone(), bg_st));

            let mut used_w = GUTTER_W + pill_col + JOIN_ENUMERATE_COLS;
            if origin_col > 0 {
                let origin_label = notice
                    .origin
                    .as_ref()
                    .map(|o| truncate_ellipsis(&o.label, origin_col))
                    .unwrap_or_default();
                let origin_pad = origin_col.saturating_sub(origin_label.width());
                spans.push(Span::styled(origin_label, dim_st));
                if origin_pad > 0 {
                    spans.push(Span::styled(" ".repeat(origin_pad), bg_st));
                }
                spans.push(Span::styled(gap.clone(), bg_st));
                used_w += origin_col + JOIN_ENUMERATE_COLS;
            }

            used_w += summary.width();
            spans.push(Span::styled(summary, fg_st));

            let right_pad = body_width.saturating_sub(used_w + time.width()).max(1);
            spans.push(Span::styled(" ".repeat(right_pad), bg_st));
            spans.push(Span::styled(time, dim_st));

            rows.push(SelectableRow::from_line(Line::from(spans)));
        }
    }

    let desired = (rows.len().max(2) as u16) + modal_chrome_rows(geometry.modal_spec());
    let bounds = content_modal_area_in(area, geometry, desired);
    let f = modal_frame(frame, bounds, theme, true, true);
    dialog.body_height = f.body.height;

    // Header: `Notices` + optional `history` + optional filter + count / active faults.
    let is_journal = dialog.mode == NoticesViewMode::Journal;
    let active_faults = lines.iter().filter(|l| l.is_active_fault()).count();
    let mut meta_parts: Vec<String> = Vec::new();
    if is_journal {
        meta_parts.push("history".to_string());
    }
    if dialog.filter != NoticesFilter::All {
        meta_parts.push(dialog.filter.label().to_string());
    }
    if !visible.is_empty() {
        meta_parts.push(format!("{}/{}", dialog.index + 1, visible.len()));
    }
    if !is_journal && active_faults > 0 {
        meta_parts.push(format!(
            "{active_faults} fault{}",
            if active_faults == 1 { "" } else { "s" }
        ));
    }
    let meta = if meta_parts.is_empty() {
        String::new()
    } else {
        format!("  {}", meta_parts.join(&" ".repeat(JOIN_ENUMERATE_COLS)))
    };
    if meta.is_empty() {
        modal_header_parts(frame, f.header, &[HeaderPart::title("Notices")], theme);
    } else {
        modal_header_parts(
            frame,
            f.header,
            &[
                HeaderPart::title("Notices"),
                HeaderPart::Text {
                    text: &meta,
                    accent: false,
                },
            ],
            theme,
        );
    }

    let follow = if dialog.follow {
        selected_row_idx
    } else {
        None
    };
    render_selectable_body(
        frame,
        f.body,
        &rows,
        &mut dialog.scroll,
        follow,
        theme,
        selection,
        layout_map,
    );

    let focused_has_thread = visible
        .get(dialog.index)
        .and_then(|&idx| lines.get(idx))
        .and_then(|n| n.origin.as_ref())
        .and_then(|o| o.thread_id.as_deref())
        .is_some();
    let history_label = if is_journal { "inbox" } else { "history" };

    let mut hints: Vec<FooterHint> = Vec::new();
    if visible.is_empty() {
        if !lines.is_empty() {
            hints.push(FooterHint::primary(Key::TAB.display(), "filter"));
        }
        hints.push(FooterHint::secondary("h", history_label));
        hints.push(FooterHint::always(Key::ESC.display(), "close"));
    } else {
        hints.push(FooterHint::navigation(keyvocab::ARROWS_UD, "select"));
        hints.push(FooterHint::primary(Key::ENTER.display(), "detail"));
        if !is_journal {
            hints.push(FooterHint::secondary("d", "dismiss"));
        }
        if focused_has_thread {
            hints.push(FooterHint::secondary("g", "tab"));
        }
        hints.push(FooterHint::secondary(Key::TAB.display(), "filter"));
        hints.push(if is_journal {
            FooterHint::primary("h", history_label)
        } else {
            FooterHint::secondary("h", history_label)
        });
        hints.push(FooterHint::secondary("c", "copy"));
        if !is_journal {
            hints.push(FooterHint::secondary("x", "clear"));
        }
        hints.push(FooterHint::always(Key::ESC.display(), "close"));
    }
    if let Some(footer) = f.footer {
        render_modal_footer(frame, footer, &hints, theme);
    }

    bounds
}

#[allow(clippy::too_many_arguments)]
fn draw_notice_detail(
    frame: &mut Frame,
    area: Rect,
    geometry: ContentModalSpec,
    body_width: usize,
    notice: &SurfaceLine,
    dialog: &mut NoticesDialog,
    theme: &Theme,
    time_format: &nuo_ui_primitives::time::TimeFormat,
    selection: &SelectionState,
    layout_map: &mut LayoutMap,
) -> Rect {
    let topic = notice.label.as_deref().unwrap_or("system");
    let breadcrumbs = breadcrumb_parts("Notices", topic);
    let gap = " ".repeat(JOIN_ENUMERATE_COLS);

    let mut rows: Vec<SelectableRow> = Vec::new();

    // Metadata line: severity band + optional origin + optional count/resolved + timestamp.
    let pill = topic_pill_text(notice, theme);
    let pill_st = if notice.resolved {
        Style::default().fg(theme.dim())
    } else {
        let band = notice_severity_band(notice, theme);
        Style::default()
            .fg(band.fg)
            .bg(band.bg)
            .add_modifier(Modifier::BOLD)
    };
    let mut meta_segments = vec![RowSegment::styled(pill, pill_st)];
    if let Some(ref origin) = notice.origin {
        meta_segments.push(RowSegment::styled(gap.clone(), Style::default()));
        meta_segments.push(RowSegment::styled(
            origin.label.clone(),
            Style::default().fg(theme.muted()),
        ));
    }
    if notice.count > 1 {
        meta_segments.push(RowSegment::styled(gap.clone(), Style::default()));
        meta_segments.push(RowSegment::styled(
            format!("(×{})", notice.count),
            Style::default().fg(theme.muted()),
        ));
    }
    if notice.resolved {
        meta_segments.push(RowSegment::styled(gap.clone(), Style::default()));
        meta_segments.push(RowSegment::styled(
            "(resolved)",
            Style::default().fg(theme.dim()),
        ));
    }
    meta_segments.push(RowSegment::styled(gap, Style::default()));
    meta_segments.push(RowSegment::styled(
        time_format.label(notice.at_ms),
        Style::default().fg(theme.dim()),
    ));
    rows.push(SelectableRow::from_segments(meta_segments));
    rows.push(SelectableRow::from_segments(vec![]));

    // Full unwrapped message (printed once, never duplicated).
    for line in notice.text.lines() {
        rows.push(SelectableRow::from_segments(vec![RowSegment::styled(
            line.to_string(),
            Style::default().fg(theme.fg()),
        )]));
    }

    // Optional technical detail body.
    if let Some(detail) = notice.detail.as_deref()
        && !detail.trim().is_empty()
    {
        rows.push(SelectableRow::from_segments(vec![]));
        for line in detail.lines() {
            rows.push(SelectableRow::from_segments(vec![RowSegment::styled(
                line.to_string(),
                Style::default().fg(theme.muted()),
            )]));
        }
    }

    let visual_rows: usize = rows.iter().map(|r| r.visual_row_count(body_width)).sum();
    let desired = (visual_rows.max(4) as u16) + modal_chrome_rows(geometry.modal_spec());
    let bounds = content_modal_area_in(area, geometry, desired);
    let f = modal_frame(frame, bounds, theme, true, true);
    dialog.body_height = f.body.height;

    modal_header_parts(frame, f.header, &breadcrumbs, theme);

    render_selectable_body(
        frame,
        f.body,
        &rows,
        &mut dialog.detail_scroll,
        None,
        theme,
        selection,
        layout_map,
    );

    let is_journal = dialog.mode == NoticesViewMode::Journal;
    let mut hints: Vec<FooterHint> = vec![FooterHint::navigation(keyvocab::ARROWS_UD, "scroll")];
    if !is_journal {
        hints.push(FooterHint::secondary("d", "dismiss"));
    }
    if notice
        .origin
        .as_ref()
        .and_then(|o| o.thread_id.as_deref())
        .is_some()
    {
        hints.push(FooterHint::secondary("g", "tab"));
    }
    hints.push(FooterHint::secondary("c", "copy"));
    hints.push(FooterHint::always(Key::ESC.display(), "list"));
    if let Some(footer) = f.footer {
        render_modal_footer(frame, footer, &hints, theme);
    }

    bounds
}

fn notice_severity_band(
    notice: &SurfaceLine,
    theme: &Theme,
) -> nuo_ui_primitives::theme::SeverityBand {
    let (accent, marker) = match notice.status {
        LineStatus::Failed => (theme.err(), "error"),
        LineStatus::Warn => (theme.warn(), "warn"),
        LineStatus::Ok => (theme.ok(), "ok"),
        LineStatus::Info => (theme.info(), "info"),
    };
    theme.severity_band(accent, marker)
}

fn topic_pill_text(notice: &SurfaceLine, theme: &Theme) -> String {
    let topic = notice.label.as_deref().unwrap_or("system");
    let band = notice_severity_band(notice, theme);
    if band.marker.is_empty() {
        format!(" {topic} ")
    } else {
        format!(" {topic} {} ", band.marker)
    }
}

#[cfg(test)]
mod tests;

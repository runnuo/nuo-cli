//! History search surface (Ctrl+R): the list panel, its query field, and the
//! read-only preview that takes the composer slot.
//!
//! The surface has two halves with one owner each:
//!
//! - **The list panel** floats above the composer. Its header carries the
//!   title and match count, its second row is the live fuzzy query field
//!   (with its own caret — the composer draft is never borrowed,
//!   `[INV-INPUT-01]`), and the body lists the whole cross-session history
//!   newest-first, filtered and ranked by the query. `↑`/`↓` (and
//!   `Ctrl+P`/`Ctrl+N` / `Ctrl+R`) walk the selection; the wheel over the
//!   panel scrolls the list.
//! - **The preview** replaces the composer (the footer's input slot) while
//!   the search is open. It shows the selected entry's full text soft-wrapped
//!   to the slot width — match highlights included — and scrolls with
//!   `PgUp`/`PgDn` (or the wheel over it) whenever the entry is taller than
//!   the pane. The slot's height is a fixed budget for the whole session, so
//!   walking candidates never resizes the footer or moves the list above it.
//!
//! Both halves disclose their overflow only when it exists: the list body
//! paints a scrollbar when it has more rows than fit, and the preview's
//! padding rows turn into `↑ N lines  PgUp` / `↓ N lines  PgDn` indicators
//! exactly when content is hidden in that direction.

use graticule::str_len;
use graticule::{
    Color, Frame, Modifier, Paragraph, Rect, Style, {Line, Span},
};
use nuo_protocol::HistoryEntry;
use unicode_width::UnicodeWidthStr;

use super::common::{caret_column, field_viewport, truncate_ellipsis};
use crate::shell::composer::{composer_text_width, fill_meta_row};
use crate::shell::composer_grid::TextGrid;
use crate::shell::composer_hints::ComposerHints;
use crate::shell::render::Theme;
use crate::shell::surfaces::{HistoryPreviewState, HistorySearchDialog};
use crate::shell::text_layout::WrappedLine;
use nuo_ui_primitives::design::{
    COMPOSER_PROMPT_PREFIX_COLS, COMPOSER_VERTICAL_CHROME_ROWS, INPUT_PROMPT_GLYPH,
    INPUT_PROMPT_PREFIX,
};
use nuo_ui_primitives::fuzzy::FuzzyMatch;
use nuo_ui_primitives::primitives::{
    ElevationContainer, SCROLL_EDGE_MARGIN, contrast_fg, render_body,
};

/// Maximum number of list rows the dropdown reserves vertically. Capped so a
/// long history stays scannable — a Ctrl+R picker is a glance surface, not a
/// full browser — and the body scrolls within this budget. Ten entries is
/// enough to recall a recent prompt at a glance; anything older is a search
/// away (the panel's query row is the live filter field).
const HISTORY_PANEL_MAX_ROWS: u16 = 10;

/// Panel rows that are not list entries: one solid padding row above the
/// header, the header itself, the query field row, and one solid padding row
/// below the list. The panel grows upward from the composer by
/// `desired_rows + HISTORY_PANEL_CHROME_ROWS`.
const HISTORY_PANEL_CHROME_ROWS: u16 = 4;

/// Columns reserved on the list body's right edge for `render_body`'s
/// scrollbar gap plus its track, so the bar lives inside the panel instead of
/// one column past the panel's right edge.
const LIST_SCROLLBAR_GUTTER: u16 = 2;

/// Preferences for rendering the input history panel.
pub struct HistoryPanelProps<'a> {
    pub history: &'a [HistoryEntry],
    pub ranked: &'a [(usize, FuzzyMatch)],
    /// The dialog entity owns the selection cursor, list scroll, query field,
    /// preview state, and the painted body rect hit-testing reads back.
    pub dialog: &'a mut HistorySearchDialog,
    /// Whether the physical caret is visible and belongs to the query field.
    pub show_caret: bool,
    pub input_rect: Rect,
    /// Rows the transient activity bar occupies immediately above the
    /// composer this frame (0 when hidden). The dropdown never grows into
    /// them.
    pub activity_height: u16,
    /// First screen row the panel may paint into — the bottom edge of the
    /// head band. The panel grows upward from the composer but never covers
    /// the tab strip or the scene bar.
    pub ceiling: u16,
}

/// Draw the history search dropdown, anchored above `input_rect`.
///
/// `ranked` is the pre-computed `(original_history_index, FuzzyMatch)` list
/// produced by `App::history_rows` — passing it in avoids a second fuzzy pass
/// per frame. The panel floats with `Recess::None` (no dimming), and the
/// composer slot below is painted as the read-only preview by
/// [`draw_history_preview`].
///
/// The returned rect is the panel's footprint (for click-outside-dismiss hit
/// testing); it is `None` when there is no room above the activity bar
/// (height 0), in which case nothing is drawn.
pub fn draw_history_panel(
    frame: &mut Frame,
    props: HistoryPanelProps<'_>,
    theme: &Theme,
) -> Option<Rect> {
    let HistoryPanelProps {
        history,
        ranked,
        dialog,
        show_caret,
        input_rect,
        activity_height,
        ceiling,
    } = props;
    // Compute the panel footprint: it grows upward from the top edge of the
    // composer. The activity bar sits flush above the composer, so reserve
    // its rows: the dropdown's ceiling is the activity bar's top edge, never
    // the composer's top edge — it must never paint over the live status bar
    // above it — and never the head band above that. Height tracks the actual
    // content (one row per entry) floored at a single body row so an
    // empty/short history reads as a sliver rather than a fixed-size box,
    // capped at the max so a huge history scrolls instead of eating the whole
    // screen.
    let activity_h = activity_height.min(input_rect.y);
    let area_top = input_rect.y.saturating_sub(activity_h);
    let ceiling = ceiling.min(area_top);
    let room_above = area_top.saturating_sub(ceiling);
    let row_count = if history.is_empty() || ranked.is_empty() {
        2
    } else {
        (ranked.len() as u16).max(1)
    };
    let desired_rows = row_count.min(HISTORY_PANEL_MAX_ROWS);
    let desired_h = desired_rows.saturating_add(HISTORY_PANEL_CHROME_ROWS);
    let panel_h = desired_h.min(room_above);
    if panel_h == 0 {
        dialog.body_top = 0;
        dialog.body_height = 0;
        return None;
    }
    // The panel grows upward from the activity bar's top edge (its reserved
    // ceiling), never from the composer's top edge: this is what keeps it out
    // of the activity bar's rows. Its footprint is [area_top - panel_h, area_top).
    let panel_y = area_top.saturating_sub(panel_h);
    let area = Rect::new(input_rect.x, panel_y, input_rect.width, panel_h);

    // The panel shares the composer's surface language so the dropdown reads as
    // an extension of the input box rather than a separate floating window: a
    // solid `panel()` fill with full panel-bg padding rows on the top and
    // bottom edges, so it breathes exactly like the composer does. No left
    // accent bar — the composer has none, and a full-height brand column would
    // read as selection/severity, which a history list is not. The edges are
    // painted by the same panel fill (no half-block `▄`/`▀` glyphs), so the
    // transition is identical across terminals.
    frame.render_widget(&mut graticule::Clear::default(), area);
    let inner = ElevationContainer::overlay().render(frame, area, theme);
    let inner_w = inner.width;
    if inner_w == 0 || inner.height == 0 {
        dialog.body_top = 0;
        dialog.body_height = 0;
        return Some(area);
    }

    // Header row: title + live count, just inside the top padding row.
    if inner.height >= 2 {
        let header_rect = Rect::new(inner.x, inner.y + 1, inner_w, 1);
        draw_header(frame, header_rect, history.len(), ranked.len(), theme);
    }
    // Query row: the live fuzzy filter, with its caret when this surface owns
    // the keyboard. Placing it here (rather than in the composer) is what
    // frees the composer slot to be the full preview.
    if inner.height >= 3 {
        let query_rect = Rect::new(inner.x, inner.y + 2, inner_w, 1);
        draw_query_row(
            frame,
            query_rect,
            &dialog.query.text,
            dialog.query.cursor,
            show_caret,
            theme,
        );
    }
    // Body sits below the query row and fills the remaining height above the
    // bottom padding row. Its rect is recorded for pointer hit-testing so a
    // click lands on the row this paint used.
    let body_top = inner.y.saturating_add(3);
    let body_height = inner.height.saturating_sub(HISTORY_PANEL_CHROME_ROWS);
    dialog.body_top = body_top;
    dialog.body_height = body_height;
    if body_height > 0 {
        let list_w = inner_w.saturating_sub(LIST_SCROLLBAR_GUTTER).max(1);
        let body_rect = Rect::new(inner.x, body_top, list_w, body_height);
        let body = list_body(history, ranked, dialog.index, theme, list_w as usize);
        let follow = dialog.follow.then_some(dialog.index);
        render_body(
            frame,
            body_rect,
            body,
            &mut dialog.scroll,
            nuo_ui_primitives::primitives::BodyRenderOptions::new(
                follow,
                SCROLL_EDGE_MARGIN,
                false,
            ),
            theme,
        );
    }

    Some(area)
}

/// Header: `History` title and the count of visible/total.
fn draw_header(frame: &mut Frame, rect: Rect, total: usize, shown: usize, theme: &Theme) {
    let title = Span::styled(
        "History",
        Style::default()
            .fg(theme.brand())
            .add_modifier(Modifier::BOLD),
    );
    let count = if total == 0 {
        Span::styled("  no history yet", Style::default().fg(theme.muted()))
    } else if shown == total {
        Span::styled(format!("  {shown}"), Style::default().fg(theme.muted()))
    } else {
        Span::styled(
            format!("  {shown}/{total}"),
            Style::default().fg(theme.muted()),
        )
    };
    frame.render_widget(&mut Paragraph::new(Line::from(vec![title, count])), rect);
}

/// Draw the live fuzzy query field: prompt prefix, horizontally scrolled text
/// viewport, and — while the caret is visible — the terminal cursor. Mirrors
/// the command palette's query line so every embedded search field reads and
/// scrolls the same way.
fn draw_query_row(
    frame: &mut Frame,
    rect: Rect,
    query: &str,
    cursor_position: usize,
    show_caret: bool,
    theme: &Theme,
) {
    let prefix_width = INPUT_PROMPT_PREFIX.width();
    let field_width = (rect.width as usize).saturating_sub(prefix_width);
    let (offset, visible) = field_viewport(query, cursor_position, field_width);
    let caret = caret_column(query, cursor_position);
    let query_span = if query.is_empty() {
        Span::styled("Search history", Style::default().fg(theme.muted()))
    } else {
        Span::styled(
            visible,
            Style::default().fg(theme.fg()).add_modifier(Modifier::BOLD),
        )
    };
    frame.render_widget(
        &mut Paragraph::new(Line::from(vec![
            Span::styled(
                INPUT_PROMPT_PREFIX,
                Style::default()
                    .fg(theme.brand())
                    .add_modifier(Modifier::BOLD),
            ),
            query_span,
        ])),
        rect,
    );
    if show_caret {
        let local = (caret as usize).saturating_sub(offset).min(field_width);
        let x = (rect.x + (prefix_width + local) as u16).min(rect.right().saturating_sub(1));
        frame.set_cursor_position((x, rect.y));
    }
}

/// Build the one-line-per-entry fuzzy list body. Multi-line entries are
/// collapsed to their first line with a trailing ` ↵ N lines` marker (the row
/// count says how much the preview holds that this row cannot show) so a long
/// prompt never breaks the single-row grid.
fn list_body<'a>(
    history: &'a [HistoryEntry],
    ranked: &'a [(usize, FuzzyMatch)],
    modal_index: usize,
    theme: &Theme,
    body_width: usize,
) -> Vec<Line<'static>> {
    let mut body: Vec<Line> = Vec::new();
    if history.is_empty() {
        body.push(Line::from(""));
        body.push(Line::from(Span::styled(
            " (no history yet — send a message to populate this list)",
            Style::default().fg(theme.muted()),
        )));
        return body;
    }
    if ranked.is_empty() {
        body.push(Line::from(""));
        body.push(Line::from(Span::styled(
            " (no matches — try a shorter or different query)",
            Style::default().fg(theme.muted()),
        )));
        return body;
    }

    // Row-number prefix " 123 " = 6 columns.
    const ROW_NUM_COLS: usize = 6;
    for (row, (orig_idx, m)) in ranked.iter().enumerate() {
        let is_selected = row == modal_index;
        let is_structured = theme.elevation.is_structured();
        let bg = if is_selected {
            theme.brand()
        } else {
            theme.panel()
        };
        let fg = if is_selected {
            contrast_fg(theme.brand())
        } else {
            theme.fg()
        };
        let (num_style, base_style, matched_style) = if is_selected {
            if is_structured {
                (
                    Style::default().add_modifier(Modifier::REVERSE),
                    Style::default().add_modifier(Modifier::REVERSE),
                    Style::default().add_modifier(Modifier::REVERSE | Modifier::UNDERLINE),
                )
            } else {
                (
                    Style::default().bg(bg).fg(contrast_fg(theme.brand())),
                    Style::default().bg(bg).fg(fg),
                    Style::default()
                        .bg(bg)
                        .fg(contrast_fg(theme.brand()))
                        .add_modifier(Modifier::UNDERLINE),
                )
            }
        } else {
            (
                Style::default().fg(theme.muted()),
                Style::default().bg(bg).fg(fg),
                Style::default()
                    .bg(bg)
                    .fg(theme.brand())
                    .add_modifier(Modifier::BOLD),
            )
        };

        let raw = history
            .get(*orig_idx)
            .map(|e| e.text.as_str())
            .unwrap_or("");
        // Collapse to a single line: take the first physical line and mark
        // continuation so a multi-line prompt reads as one row. The highlight
        // positions (computed against `raw`) map onto the first line since any
        // character past the first `\n` is dropped before truncation.
        let (first_line, multiline) = match raw.find('\n') {
            Some(i) => (&raw[..i], true),
            None => (raw, false),
        };
        // Reserve room for the row's overflow cue before truncating so it
        // never lands outside the panel edge. The cue is quantitative when
        // the width allows: ` ↵ N lines` tells the reader how much sits behind
        // the fold, falling back to ` ↵N` on a narrow panel.
        let line_count = if multiline {
            raw.split('\n').count()
        } else {
            0
        };
        let suffix = if multiline {
            if body_width >= 24 {
                format!(" ↵ {line_count} lines")
            } else {
                format!(" ↵{line_count}")
            }
        } else {
            String::new()
        };
        let entry_max = body_width.saturating_sub(ROW_NUM_COLS + str_len(&suffix));
        let entry = truncate_ellipsis(first_line, entry_max);
        let first_line_chars = first_line.chars().count();
        let matched: std::collections::HashSet<usize> = m
            .positions
            .iter()
            .copied()
            .filter(|&p| p < first_line_chars)
            .collect();

        let mut spans: Vec<Span> = Vec::with_capacity(entry.chars().count() + 2);
        spans.push(Span::styled(format!(" {:>3} ", row + 1), num_style));
        for (char_idx, c) in entry.chars().enumerate() {
            let style = if matched.contains(&char_idx) {
                matched_style
            } else {
                base_style
            };
            spans.push(Span::styled(c.to_string(), style));
        }
        if !suffix.is_empty() {
            let suffix_style = if is_selected && is_structured {
                Style::default().add_modifier(Modifier::REVERSE)
            } else {
                Style::default().bg(bg).fg(num_style.fg)
            };
            spans.push(Span::styled(suffix, suffix_style));
        }
        body.push(Line::from(spans));
    }
    body
}

/// Props for the read-only preview pane that takes the composer slot while
/// the history search is open.
pub struct HistoryPreviewProps<'a> {
    /// Full text of the entry under the list cursor; `None` when the
    /// filtered list has no rows to preview.
    pub text: Option<&'a str>,
    /// Char indices in `text` matched by the active query (empty for an empty
    /// query or no selection).
    pub matches: &'a [usize],
    /// Muted copy shown in the text area when there is no entry.
    pub placeholder: &'a str,
    /// Preview viewport state; the painter clamps it against the wrapped
    /// layout and writes the live numbers back for the paging keys.
    pub preview: &'a mut HistoryPreviewState,
    /// Whether the composer still holds unsent work behind the preview —
    /// the badge reassures it was not discarded when Ctrl+R took the slot.
    pub draft_saved: bool,
    /// Meta-row projection; the HistorySearch target selects the history verb
    /// set and width ladder.
    pub hints: &'a ComposerHints,
    /// The composer slot this pane replaces.
    pub input_rect: Rect,
}

/// Draw the selected entry's full text into the composer slot.
///
/// The pane mirrors the composer's geometry — one breathing row above, the
/// wrapped text, one gap row below, the meta row — so taking the slot reads
/// as the composer changing role rather than a second panel appearing. The
/// content is read-only: the query field lives in the list panel above, and
/// the draft stays saved behind this preview.
pub fn draw_history_preview(frame: &mut Frame, props: HistoryPreviewProps<'_>, theme: &Theme) {
    let HistoryPreviewProps {
        text,
        matches,
        placeholder,
        preview,
        draft_saved,
        hints,
        input_rect,
    } = props;
    let full_w = input_rect.width as usize;
    if full_w == 0 || input_rect.height == 0 {
        return;
    }
    let text_width = composer_text_width(full_w);
    let visible_rows = (input_rect.height as usize)
        .saturating_sub(COMPOSER_VERTICAL_CHROME_ROWS as usize)
        .max(1);
    let panel_bg = theme.input_surface();

    // Wrapped layout of the selected entry. The hidden preview (no entry, or
    // a zero-height slot) simply has no rows.
    let grid = text.map(|t| TextGrid::new(t, text_width));
    let wrapped: &[WrappedLine] = grid.as_ref().map(|g| g.rows()).unwrap_or(&[]);
    let total_rows = wrapped.len();
    let max_scroll = total_rows.saturating_sub(visible_rows);

    // Anchor a fresh view on the first fuzzy match (or the top when nothing
    // matched): refining the query or picking another entry lands the reader
    // where the match is instead of at a stale offset.
    if preview.anchor_pending {
        let anchor = match text {
            Some(t) if !matches.is_empty() => first_match_row(t, wrapped, matches),
            _ => None,
        };
        preview.offset = anchor
            .map(|row| row.saturating_sub(visible_rows / 2))
            .unwrap_or(0);
        preview.anchor_pending = false;
    }
    preview.offset = preview.offset.min(max_scroll);
    preview.max_scroll = max_scroll;
    preview.page = visible_rows;
    let offset = preview.offset;
    let hidden_above = offset;
    let hidden_below = total_rows.saturating_sub(offset + visible_rows);

    let mut lines: Vec<Line> =
        Vec::with_capacity(visible_rows + COMPOSER_VERTICAL_CHROME_ROWS as usize);

    // Row 1: breathing row — overflow-above indicator, or the preview badge.
    lines.push(preview_top_row(
        full_w,
        panel_bg,
        theme,
        hidden_above,
        draft_saved,
    ));

    // Text rows: the visible slice of the wrapped entry, prefixed like the
    // composer (`›` on the entry's first row, indent on continuation rows).
    let prompt_glyph = Span::styled(
        INPUT_PROMPT_GLYPH,
        Style::default().bg(panel_bg).fg(theme.brand()),
    );
    let prompt_gap = Span::styled(
        " ".repeat(COMPOSER_PROMPT_PREFIX_COLS - 1),
        Style::default().bg(panel_bg),
    );
    let indent = Span::styled(
        " ".repeat(COMPOSER_PROMPT_PREFIX_COLS),
        Style::default().bg(panel_bg),
    );
    let base_style = Style::default().bg(panel_bg).fg(theme.fg());
    let hit_style = Style::default()
        .bg(panel_bg)
        .fg(theme.brand())
        .add_modifier(Modifier::BOLD | Modifier::UNDERLINE);
    let blank_row = || {
        Line::from(Span::styled(
            " ".repeat(full_w),
            Style::default().bg(panel_bg),
        ))
    };

    match text {
        None => {
            // Nothing selected: state it in the first row and keep the panel
            // geometry stable with panel-bg filler rows.
            let shown = truncate_ellipsis(placeholder, text_width);
            let used = COMPOSER_PROMPT_PREFIX_COLS + str_len(&shown);
            lines.push(Line::from(vec![
                prompt_glyph.clone(),
                prompt_gap.clone(),
                Span::styled(
                    shown,
                    Style::default()
                        .bg(panel_bg)
                        .fg(theme.muted())
                        .add_modifier(Modifier::DIM),
                ),
                Span::styled(
                    " ".repeat(full_w.saturating_sub(used)),
                    Style::default().bg(panel_bg),
                ),
            ]));
            for _ in 1..visible_rows {
                lines.push(blank_row());
            }
        }
        Some(t) => {
            let matched: std::collections::HashSet<usize> = matches.iter().copied().collect();
            let start = offset.min(total_rows);
            let end = (offset + visible_rows).min(total_rows);
            for (i, wl) in wrapped[start..end].iter().enumerate() {
                let row_index = start + i;
                let mut spans = if row_index == 0 {
                    vec![prompt_glyph.clone(), prompt_gap.clone()]
                } else {
                    vec![indent.clone()]
                };
                // Fuzzy positions are char indices into the entry; translate
                // the row's byte start to a char offset so wide glyphs and
                // wraps stay aligned with the match set.
                let base_char = t[..wl.start_byte.min(t.len())].chars().count();
                push_highlighted_row(
                    &mut spans, &wl.text, base_char, &matched, base_style, hit_style,
                );
                let used = COMPOSER_PROMPT_PREFIX_COLS + str_len(&wl.text);
                spans.push(Span::styled(
                    " ".repeat(full_w.saturating_sub(used)),
                    Style::default().bg(panel_bg),
                ));
                lines.push(Line::from(spans));
            }
            for _ in (end - start)..visible_rows {
                lines.push(blank_row());
            }
        }
    }

    // Row 3: gap row — overflow-below indicator when content is hidden below.
    lines.push(preview_gap_row(full_w, panel_bg, theme, hidden_below));

    // Row 4: meta row — the same hint grammar as the composer's, with the
    // viewport readout appearing only when the entry overflows the pane.
    let position_label = (max_scroll > 0).then(|| {
        let first = offset + 1;
        let last = (offset + visible_rows).min(total_rows);
        format!("{first}–{last}/{total_rows} lines")
    });
    let mut meta = vec![Span::styled(
        " ".repeat(COMPOSER_PROMPT_PREFIX_COLS),
        Style::default().bg(panel_bg),
    )];
    fill_meta_row(&mut meta, full_w, panel_bg, theme, hints, position_label);
    lines.push(Line::from(meta));

    frame.render_widget(&mut Paragraph::new(lines), input_rect);
}

/// Row index of the first wrapped row containing a matched character.
fn first_match_row(text: &str, rows: &[WrappedLine], matches: &[usize]) -> Option<usize> {
    let first_char = *matches.iter().min()?;
    let byte = text.char_indices().nth(first_char).map(|(b, _)| b)?;
    rows.iter()
        .position(|row| byte >= row.start_byte && byte < row.end_byte)
        .or_else(|| rows.len().checked_sub(1))
}

/// Append one wrapped row's text to `spans`, grouping runs of matched and
/// plain characters so the matched slice reads as the same brand-accent
/// underline the list rows use.
fn push_highlighted_row(
    spans: &mut Vec<Span<'static>>,
    text: &str,
    base_char: usize,
    matched: &std::collections::HashSet<usize>,
    base_style: Style,
    hit_style: Style,
) {
    if text.is_empty() {
        return;
    }
    let mut run = String::new();
    let mut run_hit = false;
    let flush = |spans: &mut Vec<Span<'static>>, run: &mut String, hit: bool| {
        if !run.is_empty() {
            spans.push(Span::styled(
                std::mem::take(run),
                if hit { hit_style } else { base_style },
            ));
        }
    };
    for (ci, ch) in text.chars().enumerate() {
        let hit = matched.contains(&(base_char + ci));
        if hit != run_hit {
            flush(spans, &mut run, run_hit);
            run_hit = hit;
        }
        run.push(ch);
    }
    flush(spans, &mut run, run_hit);
}

/// Right-aligned overflow label for one preview chrome row. The page key is
/// named next to the count so the verb is disclosed exactly when the
/// direction has hidden content.
fn preview_overflow_label(dir: char, hidden: usize, full_w: usize, key: &str) -> String {
    if full_w >= 20 {
        format!("{dir} {hidden} lines  {key}")
    } else if full_w >= 10 {
        format!("{dir} {hidden} {key}")
    } else {
        format!("{dir} {hidden}")
    }
}

/// A solid panel-bg breathing row (or the monochrome top rule the composer
/// uses as its border equivalent).
fn preview_blank_row(full_w: usize, bg: Color, theme: &Theme, dir: char) -> Line<'static> {
    if !theme.elevation.is_chromatic() && dir == '↑' {
        return Line::from(Span::styled(
            theme.glyphs.border_h.repeat(full_w),
            Style::default().fg(theme.dim()),
        ));
    }
    Line::from(Span::styled(" ".repeat(full_w), Style::default().bg(bg)))
}

/// One padding row that doubles as the overflow indicator for its direction.
fn preview_chrome_row(
    full_w: usize,
    bg: Color,
    theme: &Theme,
    dir: char,
    hidden: usize,
    key: &str,
) -> Line<'static> {
    if hidden == 0 {
        return preview_blank_row(full_w, bg, theme, dir);
    }
    let label = preview_overflow_label(dir, hidden, full_w, key);
    let gap_cols = full_w.saturating_sub(label.chars().count() + 1);
    if !theme.elevation.is_chromatic() && dir == '↑' {
        return Line::from(vec![
            Span::styled(
                theme.glyphs.border_h.repeat(gap_cols),
                Style::default().fg(theme.dim()),
            ),
            Span::styled(label, Style::default().fg(theme.muted())),
            Span::styled(
                theme.glyphs.border_h.to_string(),
                Style::default().fg(theme.dim()),
            ),
        ]);
    }
    Line::from(vec![
        Span::styled(" ".repeat(gap_cols), Style::default().bg(bg)),
        Span::styled(label, Style::default().bg(bg).fg(theme.muted())),
        Span::styled(" ".to_string(), Style::default().bg(bg)),
    ])
}

/// The badge naming the slot's role when nothing is hidden above: `[preview]`
/// (plus `draft saved` when the composer still holds unsent work), degrading
/// to nothing on a panel too narrow to carry it.
fn preview_badge(full_w: usize, draft_saved: bool) -> Option<&'static str> {
    if draft_saved && full_w >= 26 {
        Some("[preview  draft saved]")
    } else if full_w >= 11 {
        Some("[preview]")
    } else {
        None
    }
}

/// Top chrome row: overflow-above indicator wins (clipped content is a
/// spatial fact about this row), otherwise the preview badge, otherwise a
/// blank breathing row.
fn preview_top_row(
    full_w: usize,
    bg: Color,
    theme: &Theme,
    hidden_above: usize,
    draft_saved: bool,
) -> Line<'static> {
    if hidden_above > 0 {
        return preview_chrome_row(full_w, bg, theme, '↑', hidden_above, "PgUp");
    }
    let Some(label) = preview_badge(full_w, draft_saved) else {
        return preview_blank_row(full_w, bg, theme, '↑');
    };
    let gap_cols = full_w.saturating_sub(label.chars().count() + 1);
    if !theme.elevation.is_chromatic() {
        return Line::from(vec![
            Span::styled(
                theme.glyphs.border_h.repeat(gap_cols),
                Style::default().fg(theme.dim()),
            ),
            Span::styled(
                label,
                Style::default()
                    .fg(theme.brand())
                    .add_modifier(Modifier::DIM),
            ),
            Span::styled(
                theme.glyphs.border_h.to_string(),
                Style::default().fg(theme.dim()),
            ),
        ]);
    }
    Line::from(vec![
        Span::styled(" ".repeat(gap_cols), Style::default().bg(bg)),
        Span::styled(
            label,
            Style::default()
                .bg(bg)
                .fg(theme.brand())
                .add_modifier(Modifier::DIM),
        ),
        Span::styled(" ".to_string(), Style::default().bg(bg)),
    ])
}

/// Bottom gap row: overflow-below indicator when content is hidden below.
fn preview_gap_row(full_w: usize, bg: Color, theme: &Theme, hidden_below: usize) -> Line<'static> {
    preview_chrome_row(full_w, bg, theme, '↓', hidden_below, "PgDn")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_overflow_label_degrades_with_width() {
        assert_eq!(
            preview_overflow_label('↑', 12, 40, "PgUp"),
            "↑ 12 lines  PgUp"
        );
        assert_eq!(preview_overflow_label('↑', 12, 12, "PgUp"), "↑ 12 PgUp");
        assert_eq!(preview_overflow_label('↑', 12, 6, "PgUp"), "↑ 12");
    }

    #[test]
    fn preview_badge_degrades_with_width() {
        assert_eq!(preview_badge(80, true), Some("[preview  draft saved]"));
        assert_eq!(preview_badge(80, false), Some("[preview]"));
        assert_eq!(preview_badge(20, true), Some("[preview]"));
        assert_eq!(preview_badge(6, true), None);
    }
}

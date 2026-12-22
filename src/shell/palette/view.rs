//! Drawing a [`Projection`]. The view decides nothing: every row, keycap,
//! reason and highlight comes from the projection.
//!
//! One line holds one kind of fact, and one fact is stated once:
//!
//! - columns: the title owns the left edge, a danger word sits in a fixed slot,
//!   and the chord closes the line. A blocked row's reason is *not* in that
//!   column — it is prose, and prose in a column of chords reads as a chord.
//! - the chord legend lives in the query placeholder only, never also in the
//!   footer;
//! - the reason for the selected row is stated once, under the list.

use graticule::{Color, Frame, Line, Modifier, Paragraph, Rect, Span, Style};
use unicode_width::UnicodeWidthStr;

use crate::shell::keymap::{Availability, DangerLevel};
use crate::shell::render::Theme;
use nuo_ui_primitives::components::list::row_style;
use nuo_ui_primitives::design::INPUT_PROMPT_PREFIX;
use nuo_ui_primitives::elevation::{HeaderPart, modal_header_parts};
use nuo_ui_primitives::primitives::{
    FixedModalSpec, FooterHint, modal_area, modal_frame, render_modal_footer,
};
use nuo_view::components::selectable_body::{SelectableRow, render_selectable_body};
use nuo_view::model::layout::LayoutMap;
use nuo_view::model::selection::SelectionState;

use super::query::Facet;
use super::rank::{Projection, Ranked, Row};

/// Width of the danger-token slot: the widest token the vocabulary has
/// (`caution`). Fixed so the tokens stack down one column.
const DANGER_SLOT: usize = 7;
/// Breathing room between the danger slot and the chord column, so a state
/// token and a keycap are not read as one phrase.
const DANGER_GAP: usize = 3;

pub(crate) struct PaletteProps<'a> {
    pub query: &'a str,
    pub cursor_position: usize,
    pub projection: &'a Projection,
    /// Index into `projection.entries`.
    pub selected: usize,
    /// Scroll offset over `projection.rows`.
    pub scroll: &'a mut usize,
    pub show_caret: bool,
}

/// The query line's rest state. The sigil legend is taught here, where the
/// typing happens, and nowhere else: `draw` never also repeats it in the
/// footer. It drops whole rather than clipping a word.
fn placeholder(field_width: usize) -> String {
    let facets: Vec<String> = Facet::SIGILS
        .iter()
        .map(|(sigil, _, label)| format!("{sigil} {label}"))
        .collect();
    [
        format!("Search  {}", facets.join("  ")),
        "Search".to_string(),
    ]
    .into_iter()
    .find(|text| text.width() <= field_width)
    .unwrap_or_default()
}

/// Draw the palette and return its outer rect.
pub(crate) fn draw(
    frame: &mut Frame,
    props: PaletteProps<'_>,
    theme: &Theme,
    selection: &SelectionState,
    layout_map: &mut LayoutMap,
) -> Rect {
    let PaletteProps {
        query,
        cursor_position,
        projection,
        selected,
        scroll,
        show_caret,
    } = props;
    let outer = modal_area(frame, FixedModalSpec::PROVIDER);
    let f = modal_frame(frame, outer, theme, true, true);
    modal_header_parts(
        frame,
        f.header,
        &[
            HeaderPart::title("Commands"),
            HeaderPart::Text {
                text: "  ",
                accent: false,
            },
            HeaderPart::Text {
                text: &projection.here,
                accent: false,
            },
        ],
        theme,
    );

    let body = f.body;
    let line = |offset: u16| Rect {
        x: body.x,
        y: body.y + offset,
        width: body.width,
        height: 1,
    };

    // Query line.
    let query_rect = line(0);
    let prefix_width = INPUT_PROMPT_PREFIX.width();
    let field_width = (query_rect.width as usize).saturating_sub(prefix_width);
    let (offset, visible) =
        crate::shell::overlays::common::field_viewport(query, cursor_position, field_width);
    let caret = crate::shell::overlays::common::caret_column(query, cursor_position);
    let query_span = if query.is_empty() {
        Span::styled(placeholder(field_width), Style::default().fg(theme.muted()))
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
        query_rect,
    );
    if show_caret {
        let local = (caret as usize).saturating_sub(offset).min(field_width);
        let x = (query_rect.x + (prefix_width + local) as u16)
            .min(query_rect.right().saturating_sub(1));
        frame.set_cursor_position((x, query_rect.y));
    }

    // A detail line needs room for at least a few list rows above it.
    let show_detail = body.height >= 8;
    // Chrome yields to rows: a palette that shows no row cannot answer the
    // query, so the rule gives up its row before the list does.
    let show_rule = body.height >= if show_detail { 6 } else { 3 };
    let list_top = u16::from(show_rule) + 1;
    let chrome_rows = list_top + if show_detail { 2 } else { 0 };
    let separator = |frame: &mut Frame, rect: Rect| {
        frame.render_widget(
            &mut Paragraph::new(Line::from(Span::styled(
                "─".repeat(rect.width as usize),
                Style::default().fg(theme.dim()),
            ))),
            rect,
        );
    };
    if show_rule {
        separator(frame, line(1));
    }
    let list_rect = Rect {
        x: body.x,
        y: body.y + list_top,
        width: body.width,
        height: body.height.saturating_sub(chrome_rows),
    };

    let width = list_rect.width as usize;
    let selected_row = projection.row_of(selected);
    let rows: Vec<SelectableRow> = if projection.rows.is_empty() {
        vec![SelectableRow::from_line(Line::from(Span::styled(
            "  Nothing matches",
            Style::default().fg(theme.muted()),
        )))]
    } else {
        projection
            .rows
            .iter()
            .enumerate()
            .map(|(row_index, row)| match row {
                Row::Header(section) => SelectableRow::from_line(Line::from(Span::styled(
                    section.title(),
                    Style::default().fg(theme.muted()),
                ))),
                Row::Entry(index) => SelectableRow::from_line(entry_line(
                    &projection.entries[*index],
                    Some(row_index) == selected_row,
                    width,
                    theme,
                )),
            })
            .collect()
    };
    render_selectable_body(
        frame,
        list_rect,
        &rows,
        scroll,
        selected_row,
        theme,
        selection,
        layout_map,
    );

    if show_detail {
        // The list ends one blank row above the detail, so no second rule is
        // needed to say where the rows stop.
        let budget = body.width as usize;
        let detail = projection
            .selected(selected)
            .map(|ranked| match ranked.entry.availability {
                Availability::Available => Span::styled(
                    crate::shell::overlays::common::truncate_ellipsis(ranked.entry.detail, budget),
                    Style::default().fg(theme.dim()),
                ),
                Availability::Unavailable(reason) => Span::styled(
                    crate::shell::overlays::common::truncate_ellipsis(reason, budget),
                    Style::default().fg(theme.muted()),
                ),
            })
            .unwrap_or_else(|| Span::raw(""));
        frame.render_widget(
            &mut Paragraph::new(Line::from(detail)),
            line(body.height - 1),
        );
    }

    if let Some(footer) = f.footer {
        render_modal_footer(
            frame,
            footer,
            &[
                FooterHint::navigation("↑↓", "move"),
                FooterHint::primary("Enter", "run"),
                FooterHint::always("Esc", "close"),
            ],
            theme,
        );
    }
    outer
}

fn entry_line(ranked: &Ranked, is_selected: bool, width: usize, theme: &Theme) -> Line<'static> {
    let entry = &ranked.entry;
    let rs = row_style(is_selected, theme);
    let available = entry.is_available();
    let bg = if is_selected { rs.bg } else { Color::Reset };
    let base = Style::default().bg(bg);
    // A blocked row is an inert locked row, so it takes `dim()`; `muted()` is
    // the idle tone for metadata that is merely secondary.
    let title_style = match (available, is_selected) {
        (false, true) => base.fg(rs.dim),
        (false, false) => base.fg(theme.dim()),
        (true, true) => base.fg(rs.fg).add_modifier(Modifier::BOLD),
        (true, false) => base.fg(theme.fg()),
    };
    let hit_style = title_style
        .fg(if is_selected { rs.fg } else { theme.brand() })
        .add_modifier(Modifier::UNDERLINE);

    // The danger word is a state token, not a suffix of the title: it belongs in
    // its own slot so the tokens stack down one column.
    let danger = match entry.danger {
        DangerLevel::Dangerous => Some(("danger", theme.err(), Modifier::BOLD)),
        DangerLevel::Cautious => Some(("caution", theme.warn(), Modifier::empty())),
        DangerLevel::Safe => None,
    };

    // One column, one fact: the chord this row duplicates. An entry that cannot
    // run keeps its chord visible (dimmed) and explains itself once, under the
    // list, instead of turning this column into prose.
    let right = entry
        .keycap
        .map(|key| key.display().to_string())
        .or_else(|| entry.alias.map(str::to_string))
        .unwrap_or_default();
    let right_style = base.fg(match (available, is_selected) {
        (_, true) => rs.dim,
        (true, false) => theme.muted(),
        (false, false) => theme.dim(),
    });

    // The key is the actionable fact, so it wins the columns: a title long
    // enough to push the chord off the line is the thing that elides, never the
    // chord. A danger row also reserves its slot outright, so the tokens keep
    // their column instead of collapsing into the title.
    let reserved = if right.is_empty() {
        0
    } else {
        right.width() + 2
    } + if danger.is_some() {
        DANGER_GAP + DANGER_SLOT
    } else {
        0
    };
    let room = width.saturating_sub(2 + reserved);
    let (title, elided) = if entry.title.width() > room {
        (
            crate::shell::overlays::common::truncate_ellipsis(&entry.title, room.max(1)),
            true,
        )
    } else {
        (entry.title.to_string(), false)
    };

    let mut spans = vec![Span::styled("  ", base)];
    // Group adjacent chars that share a style into one span.
    let mut run = String::new();
    let mut run_hit = false;
    for (i, ch) in title.chars().enumerate() {
        // An elided title no longer maps character-for-character onto the
        // matched positions, so it loses the highlight rather than lying.
        let hit = !elided && ranked.positions.contains(&i);
        if hit != run_hit && !run.is_empty() {
            let style = if run_hit { hit_style } else { title_style };
            spans.push(Span::styled(std::mem::take(&mut run), style));
        }
        run_hit = hit;
        run.push(ch);
    }
    if !run.is_empty() {
        spans.push(Span::styled(
            run,
            if run_hit { hit_style } else { title_style },
        ));
    }
    let mut cursor: usize = spans.iter().map(|s| s.content.width()).sum();
    let right_width = right.width();
    let tail = if right.is_empty() { 0 } else { right_width + 2 };
    if let Some((word, tone, weight)) = danger {
        let tone = base
            .fg(if is_selected { rs.fg } else { tone })
            .add_modifier(weight);
        let slot_end = width.saturating_sub(tail).saturating_sub(DANGER_GAP);
        let slot_start = slot_end.saturating_sub(DANGER_SLOT);
        if slot_start > cursor {
            spans.push(Span::styled(" ".repeat(slot_start - cursor), base));
            spans.push(Span::styled(
                format!("{:>slot_width$}", word, slot_width = DANGER_SLOT),
                tone,
            ));
            cursor = slot_end;
        } else {
            spans.push(Span::styled(format!("  {word}"), tone));
            cursor += 2 + word.width();
        }
    }
    if !right.is_empty() && width >= cursor + tail {
        spans.push(Span::styled(" ".repeat(width - right_width - cursor), base));
        spans.push(Span::styled(right, right_style));
    } else if width > cursor {
        spans.push(Span::styled(" ".repeat(width - cursor), base));
    }

    let mut line = Line::from(spans);
    if is_selected && !theme.elevation.is_chromatic() {
        for span in &mut line.spans {
            span.style = span.style.add_modifier(Modifier::REVERSE);
        }
    }
    line
}

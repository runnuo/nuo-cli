//! Components settings panel: interactive component disclosure, expansion
//! defaults, and behavior.
//!
//! Row order is defined **once**, in [`row_for_index`], and both the renderer
//! and the activation dispatcher resolve their rows through it — so the panel
//! and the keys that change it can never disagree about what row *n* means.
//!
//! ## Row grammar
//!
//! Like the Appearance panel, a row is two visual lines: the identity line
//! (label + state badge) and, on its own line beneath, the component's
//! description (flush from column 0). State is carried by color, never by a
//! `●`/`○` glyph: an enabled row highlights its label text, and the hover/cursor
//! band paints the whole row.
//!
//! Component rows use semantic group IDs. Every producer of the same result
//! kind shares one setting, including tools absent from the current catalog.

use graticule_canvas::{Color, Frame, Line, Modifier, Rect, Span, Style};
use unicode_width::UnicodeWidthStr;

use super::{ScrollableRects, SettingsProps, render_scrollable_indexed};
use crate::disclosure_config::{COMPONENTS, Component, DisclosureSource};

/// The disclosure badge a row renders in its third column.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BadgeStyle {
    Auto,
    /// Open / closed by default (`[ Expanded ]` / `[ Collapsed ]`).
    Expanded,
    /// On / off switch (`[ Enabled ]` / `[ Disabled ]`).
    Enabled,
}

/// Identity of one Components-panel row.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ComponentRowId {
    /// `[tui.default_expanded] thinking` — model reasoning traces.
    Reasoning,
    /// Group of results with the same disclosure preference.
    Tool(&'static Component),
    /// Auto-scroll on expand (`[tui] expand_auto_scroll`).
    AutoScroll,
}

/// The behaviour rows trailing the tool component rows. Reasoning leads the
/// panel because it is the one non-tool interactive entry every transcript
/// carries.
const BEHAVIOR_ROWS: [ComponentRowId; 1] = [ComponentRowId::AutoScroll];

/// Count of selectable rows in the Components panel. Derived from the tool
/// registry — never a literal.
pub fn item_count() -> usize {
    1 + COMPONENTS.len() + BEHAVIOR_ROWS.len()
}

/// Resolve a detail index to its row identity. This is the single ordering
/// definition the renderer and the dispatcher share.
pub fn row_for_index(index: usize) -> Option<ComponentRowId> {
    if index == 0 {
        return Some(ComponentRowId::Reasoning);
    }
    let tool_index = index - 1;
    if let Some(component) = COMPONENTS.get(tool_index) {
        return Some(ComponentRowId::Tool(component));
    }
    BEHAVIOR_ROWS.get(tool_index - COMPONENTS.len()).copied()
}

/// The row's panel copy, badge kind, and current state, resolved from live
/// config. `None` for an out-of-range index (the caller renders nothing).
fn row_view(
    id: ComponentRowId,
    tui_config: &crate::tui_config::TuiConfig,
) -> (&'static str, &'static str, BadgeStyle, bool) {
    match id {
        ComponentRowId::Reasoning => (
            "Reasoning Traces (Thinking)",
            "Expand model reasoning traces and chain-of-thought by default",
            BadgeStyle::Expanded,
            crate::tui_config::reasoning_default_expanded(tui_config),
        ),
        ComponentRowId::Tool(component) => (
            component.label,
            component.description,
            if tui_config.disclosure_default(component.id).is_some() {
                BadgeStyle::Expanded
            } else {
                BadgeStyle::Auto
            },
            tui_config.disclosure_default(component.id).unwrap_or(false),
        ),
        ComponentRowId::AutoScroll => (
            "Auto-Scroll on Expand",
            "Automatically follow new turns when expanding collapsible steps",
            BadgeStyle::Enabled,
            tui_config.expand_auto_scroll,
        ),
    }
}

pub(super) fn draw_components_detail(
    frame: &mut Frame,
    body: Rect,
    props: &mut SettingsProps<'_>,
    focused: bool,
) -> ScrollableRects {
    let mut lines: Vec<Line<'static>> = Vec::new();
    let mut selectable: Vec<(usize, usize)> = Vec::new();
    let mut selected_line = None;
    let body_width = body.width.max(1) as usize;

    for i in 0..item_count() {
        let Some(id) = row_for_index(i) else {
            break;
        };
        let (label, description, badge_style, is_active) = row_view(id, props.tui_config);

        let is_cursor = i == props.detail_index;
        let is_hover = props.hover_index == Some(i);
        if is_cursor {
            selected_line = Some(lines.len());
        }
        selectable.push((i, lines.len()));

        // State is carried by color, never by a `●`/`○` glyph (matching the
        // Appearance panel): an *enabled* row highlights its label text, and the
        // hover/cursor band paints the whole row. The row is dressed by the
        // shared palette-derived band when the pointer rests on it or the
        // keyboard cursor owns it; the band is `Reset` on monochrome,
        // where the text cue carries the state.
        let banded = is_hover || (is_cursor && focused);
        let band = if banded {
            props.theme.row_hover_band(&[])
        } else {
            Color::Reset
        };

        // An active row reads through its highlighted label; every other row
        // rests on the plain foreground. The text is re-contrasted against the
        // band so it never sinks into the highlight.
        let base_label = if is_active {
            props.theme.brand()
        } else {
            props.theme.fg()
        };
        let label_fg = props.theme.band_text(band, base_label);

        let badge = match badge_style {
            BadgeStyle::Auto => "[ Auto ]",
            BadgeStyle::Expanded => {
                if is_active {
                    "[ Expanded ]"
                } else {
                    "[ Collapsed ]"
                }
            }
            BadgeStyle::Enabled => {
                if is_active {
                    "[ Enabled ]"
                } else {
                    "[ Disabled ]"
                }
            }
        };

        // Identity line: label + badge. The description moves to its own line
        // beneath (flush from column 0), so the row never wraps mid-phrase at
        // narrow widths.
        let mut row = vec![
            Span::styled(
                label,
                Style::default().fg(label_fg).add_modifier(Modifier::BOLD),
            ),
            Span::raw("  "),
            Span::styled(
                badge,
                Style::default()
                    .fg(props.theme.band_text(band, props.theme.brand()))
                    .add_modifier(Modifier::BOLD),
            ),
        ];
        let used: usize = row.iter().map(|span| span.width()).sum();
        if used < body_width {
            row.push(Span::styled(
                " ".repeat(body_width - used),
                Style::default().bg(band),
            ));
        }
        lines.push(Line::from(row).style(Style::default().bg(band)));

        // Description on its own line, wrapped to the full width; each wrapped
        // row is padded so the band stays full-width.
        let desc_fg = props.theme.band_text(band, props.theme.muted());
        let wrapped = crate::text_layout::wrap_text(description, body_width);
        for segment in &wrapped {
            let mut spans = vec![Span::styled(
                segment.text.clone(),
                Style::default().fg(desc_fg),
            )];
            let used = segment.text.width();
            if used < body_width {
                spans.push(Span::styled(
                    " ".repeat(body_width - used),
                    Style::default().bg(band),
                ));
            }
            lines.push(Line::from(spans).style(Style::default().bg(band)));
        }

        lines.push(Line::from(""));
    }

    render_scrollable_indexed(
        frame,
        body,
        lines,
        props.detail_scroll,
        selected_line,
        &selectable,
        props.theme,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_semantic_component_has_one_stable_setting() {
        let mut keys = std::collections::HashSet::new();
        assert_eq!(item_count(), COMPONENTS.len() + 2);
        assert_eq!(row_for_index(0), Some(ComponentRowId::Reasoning));
        for (offset, component) in COMPONENTS.iter().enumerate() {
            assert!(keys.insert(component.id));
            let id = ComponentRowId::Tool(component);
            assert_eq!(row_for_index(1 + offset), Some(id));
            let mut config = crate::tui_config::TuiConfig::default();
            for (badge, enabled) in [
                (BadgeStyle::Auto, false),
                (BadgeStyle::Expanded, true),
                (BadgeStyle::Expanded, false),
            ] {
                let (_, _, actual, is_active) = row_view(id, &config);
                assert_eq!((actual, is_active), (badge, enabled));
                crate::tui_config::cycle_component_disclosure(&mut config, component);
            }
            assert!(config.default_expanded.is_empty());
        }
        assert_eq!(
            row_for_index(item_count() - 1),
            Some(ComponentRowId::AutoScroll)
        );
        assert_eq!(row_for_index(item_count()), None);
    }

    /// Every row the panel renders must carry enough copy to be understood
    /// without the transcript in view.
    #[test]
    fn every_row_renders_copy_and_a_badge() {
        let config = crate::tui_config::TuiConfig::default();
        for i in 0..item_count() {
            let id = row_for_index(i).expect("index in range must resolve");
            let (label, description, _badge, _active) = row_view(id, &config);
            assert!(!label.trim().is_empty(), "row {i} has no label");
            assert!(
                !description.trim().is_empty(),
                "row {i} ({label}) has no description"
            );
        }
    }
}

//! Local extensions, server plugin management and runtime information.

use graticule_canvas::{Frame, Line, Modifier, Rect, Span, Style};

use super::{ScrollableRects, SettingsProps, render_scrollable_indexed};

/// Count of items in the System settings panel.
pub fn item_count() -> usize {
    5
}

pub(super) fn draw_system_detail(
    frame: &mut Frame,
    body: Rect,
    props: &mut SettingsProps<'_>,
    _focused: bool,
) -> ScrollableRects {
    let mut lines: Vec<Line<'static>> = Vec::new();

    let plugins = if props.cli_plugins.is_empty() {
        "(none)".to_owned()
    } else {
        props.cli_plugins.join(", ")
    };
    let items = [
        ("CLI plugins", plugins.as_str()),
        ("Server plugins", "nuo-server plugin list"),
        (
            "Workspace",
            if props.workspace.is_empty() {
                "(none)"
            } else {
                props.workspace
            },
        ),
        ("TUI Engine", "In-House Grid-Diff Engine"),
        ("Version", env!("CARGO_PKG_VERSION")),
    ];

    let stacked = body.width < 44;
    let indent = if stacked { 3 } else { 21 };
    let width = usize::from(body.width.saturating_sub(indent).max(1));
    let label_style = Style::default().fg(props.theme.muted());
    let value_style = Style::default()
        .fg(props.theme.fg())
        .add_modifier(Modifier::BOLD);
    for (label, val) in items {
        if stacked {
            lines.push(Line::from(Span::styled(format!("   {label}"), label_style)));
        }
        for (row, segment) in crate::text_layout::wrap_text(val, width)
            .into_iter()
            .enumerate()
        {
            let prefix = if !stacked && row == 0 {
                format!("   {label:<18}")
            } else {
                " ".repeat(usize::from(indent))
            };
            lines.push(Line::from(vec![
                Span::styled(prefix, label_style),
                Span::styled(segment.text, value_style),
            ]));
        }
        lines.push(Line::from(""));
    }

    render_scrollable_indexed(
        frame,
        body,
        lines,
        props.detail_scroll,
        None,
        &[],
        props.theme,
    )
}

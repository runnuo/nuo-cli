//! Port & Network Sharing modal (via Command Palette or `/port`).
//!
//! Listener configuration belongs to the server operator.

use crate::shell::render::Theme;
use graticule::{Frame, Line, Rect, Span, Style};
use nuo_ui_primitives::primitives::{
    ContentModalSpec, FooterHint, content_modal_area, modal_chrome_rows, modal_frame, render_body,
    render_modal_footer,
};

#[allow(clippy::too_many_arguments)]
pub fn draw_port_modal(
    frame: &mut Frame,
    port: u16,
    active: bool,
    remote: bool,
    local_path: &str,
    notice: Option<&str>,
    loading: bool,
    loaded: bool,
    spinner_phase: usize,
    theme: &Theme,
) -> Rect {
    let geometry = ContentModalSpec::TOOLS;
    let desired = 8 + modal_chrome_rows(geometry.modal_spec());
    let area = content_modal_area(frame, geometry, desired);
    let f = modal_frame(frame, area, theme, true, true);

    crate::shell::overlays::common::modal_header_refreshing(
        frame,
        f.header,
        "Port & Remote Sharing",
        loading && loaded,
        spinner_phase,
        theme,
    );

    let mut body: Vec<Line> = Vec::new();
    body.push(Line::from(""));

    if loading && !loaded {
        body.push(Line::from(vec![
            Span::styled("  Status:       ", Style::default().fg(theme.muted())),
            Span::styled(
                "Synchronizing endpoints with server...",
                Style::default().fg(theme.brand()),
            ),
        ]));
    } else if !active && notice.is_some() {
        body.push(Line::from("  Endpoint status unavailable"));
    } else if active {
        body.push(Line::from(vec![
            Span::styled("  TCP Listener: ", Style::default().fg(theme.muted())),
            Span::styled(
                if !theme.elevation.is_chromatic() {
                    "* Active "
                } else {
                    "● Active "
                },
                Style::default().fg(theme.success),
            ),
            Span::styled(format!("(port {})", port), Style::default().fg(theme.fg())),
        ]));
        if !remote {
            body.push(Line::from(vec![
                Span::styled("  Address:      ", Style::default().fg(theme.muted())),
                Span::styled(
                    format!("ws://127.0.0.1:{}/", port),
                    Style::default().fg(theme.brand()),
                ),
            ]));
        }
    } else {
        body.push(Line::from(vec![
            Span::styled("  TCP Listener: ", Style::default().fg(theme.muted())),
            Span::styled("○ Disabled ", Style::default().fg(theme.dim())),
            Span::styled(
                "(zero-attack-surface local IPC posture)",
                Style::default().fg(theme.muted()),
            ),
        ]));
        let lp_display = if local_path.is_empty() {
            "Not advertised".to_string()
        } else {
            local_path.to_string()
        };
        body.push(Line::from(vec![
            Span::styled("  Local IPC:    ", Style::default().fg(theme.muted())),
            Span::styled(lp_display, Style::default().fg(theme.fg())),
        ]));
        body.push(Line::from(vec![
            Span::styled("  Hint:         ", Style::default().fg(theme.muted())),
            Span::styled(
                "Manage remote access on the server host.",
                Style::default().fg(theme.brand()),
            ),
        ]));
    }

    if let Some(msg) = notice {
        body.push(Line::from(""));
        body.push(Line::from(vec![
            Span::styled("  Notice:       ", Style::default().fg(theme.success)),
            Span::styled(msg.to_string(), Style::default().fg(theme.success)),
        ]));
    }

    let mut scroll = 0;
    render_body(
        frame,
        f.body,
        body,
        &mut scroll,
        nuo_ui_primitives::primitives::BodyRenderOptions::new(None, 0, false),
        theme,
    );

    if let Some(fo) = f.footer {
        let mut hints = Vec::new();
        if active && !remote && (!loading || loaded) {
            hints.push(FooterHint::secondary("y", "copy connect cmd"));
        }
        hints.push(FooterHint::always(
            crate::shell::keymap::Key::ESC.display(),
            "close",
        ));
        render_modal_footer(frame, fo, &hints, theme);
    }

    area
}

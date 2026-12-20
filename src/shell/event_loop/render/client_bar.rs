//! Global server state and client commands share one row below every scene.
use super::{App, UiKey, render};
use crate::shell::{app::state::ClientLinkPhase, keymap::CommandId, ui::ComponentTree};
use graticule::{Color, Frame, Line, Modifier, Paragraph, Rect, Span, Style};
use nuo_protocol::ServerPhase;
use unicode_width::UnicodeWidthStr;

fn status(app: &App, theme: &render::Theme) -> (String, Color) {
    let pending = theme.warn();
    let fault = theme.err();
    match &app.link.phase {
        ClientLinkPhase::Connecting { .. } => ("Connecting".into(), pending),
        ClientLinkPhase::Reconnecting {
            attempt,
            max_attempts,
            ..
        } => (format!("Reconnecting {attempt}/{max_attempts}"), pending),
        ClientLinkPhase::Failed { .. } => ("Failed".into(), fault),
        ClientLinkPhase::Connected { .. } if app.link.link_down => ("Disconnected".into(), fault),
        ClientLinkPhase::Connected { .. } => match &app.session.server_phase {
            ServerPhase::Ready => (
                if app.link.remote { "Remote" } else { "Local" }.into(),
                theme.ok(),
            ),
            ServerPhase::Initializing { .. } => ("Initializing".into(), pending),
            ServerPhase::Reloading => ("Reloading".into(), pending),
            ServerPhase::Draining { .. } => ("Draining".into(), pending),
            ServerPhase::Failed { .. } => ("Failed".into(), fault),
        },
    }
}

pub(super) fn draw(app: &App, frame: &mut Frame<'_>, ui: &mut ComponentTree) {
    let area = frame.area();
    if area.width < render::MIN_TERMINAL_COLS || area.height < render::MIN_TERMINAL_ROWS {
        return;
    }
    let theme = &app.surfaces.theme;
    let row = Rect::new(area.x, area.bottom() - 1, area.width, 1);
    let fill = Style::default().bg(theme.tabbar_bg()).fg(theme.muted());
    let (state, tone) = status(app, theme);
    let key = |id| {
        app.surfaces
            .key_overrides
            .effective_binding(id)
            .map(|k| k.display().to_string())
    };
    let commands = key(CommandId::CommandPalette);
    let help = key(CommandId::OpenHelp);
    let unread = app.unread_notices();
    let badge = app
        .has_unread_notice_fault()
        .then(|| format!("[!{unread}]"));
    let dev = crate::dev_env::is_active();
    let inset = nuo_ui_primitives::design::TABBAR_H_INSET;
    let mut left = vec![
        Span::styled(" ".repeat(inset as usize), fill),
        Span::styled(format!("● {state}"), fill.fg(tone)),
    ];
    if dev {
        left.push(Span::styled(
            "  DEV",
            fill.fg(theme.warn()).add_modifier(Modifier::BOLD),
        ));
    }
    let line = Line::from(left);
    let mut available = (row.width as usize).saturating_sub(line.width() + inset as usize);
    // Paint the entire row, including both insets and the space between actions.
    frame.render_widget(&mut graticule::Block::default().style(fill), row);
    frame.render_widget(&mut Paragraph::new(line).style(fill), row);
    // Reserve complete hit targets first. Drop descriptions before keys.
    let mut items = Vec::with_capacity(3);
    for (id, text, suffix) in [
        (UiKey::NoticesBadge, badge, ""),
        (UiKey::ClientHelp, help, " Help"),
        (UiKey::ClientCommands, commands, " Commands"),
    ] {
        if let Some(text) = text {
            let needed = text.width() + 2;
            if needed <= available {
                available -= needed;
                items.push((id, text, suffix));
            }
        }
    }
    let mut right = row.right() - inset;
    // Keep help against the right inset regardless of the notification count.
    items.sort_by_key(|(id, _, _)| match id {
        UiKey::ClientHelp => 0,
        UiKey::NoticesBadge => 1,
        _ => 2,
    });
    for (id, mut text, suffix) in items {
        if suffix.len() <= available {
            available -= suffix.len();
            text.push_str(suffix);
        }
        let width = text.width() as u16;
        let rect = Rect::new(right - width, row.y, width, 1);
        let style = match id {
            UiKey::NoticesBadge => fill.fg(theme.warn()).add_modifier(Modifier::BOLD),
            UiKey::ClientHelp
                if app.surfaces.tab_hover == Some(nuo_view::view_header::TabBarHover::Help) =>
            {
                fill.bg(theme.tabbar_hover_bg()).fg(theme.fg())
            }
            _ => fill,
        };
        frame.render_widget(&mut Paragraph::new(text).style(style), rect);
        ui.mount(id, rect);
        right = rect.x.saturating_sub(2);
    }
}

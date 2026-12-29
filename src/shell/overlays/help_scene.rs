//! The sovereign Vim-style hyperlinked Help manual tab (`SceneKind::Help`).
//!
//! Every Help entry point (`F1`, `Alt-h`, Blank Tab, client bar, command
//! palette) opens or focuses this tab directly. Renders the pure
//! [`HelpDocument`] built by [`super::help::build_help_document`], mounts exact
//! `UiKey::HelpLink(idx)` hit targets for every visible `|link|`, tracks the
//! active `*tag*` section and jump trail in the SceneBar, and hosts the live
//! `/` search bar in the footer.

use graticule::{Frame, Line, Modifier, Rect, Span, Style};

use super::help::{HelpVisualState, build_help_document};
use crate::shell::app::state::HelpReferenceState;
use crate::shell::palette::PaletteContext;
use crate::shell::render::Theme;
use nuo_ui_primitives::components::footer::{FooterHint, FooterPriority, footer_overflows};
use nuo_ui_primitives::primitives::{draw_scrollbar, render_modal_footer};
use nuo_view::scene_frame::{SceneHead, SceneSkeleton, draw_scene_frame};
use nuo_view::view_header::{SceneKind, TabBarNavRects, TabBarProps, ViewHints};

/// Rects the Help tab reports so pointer targets can be mounted.
#[derive(Debug, Clone, Default)]
pub struct HelpSceneRects {
    pub area: Rect,
    pub body: Rect,
    pub tab_bar_rect: Option<Rect>,
    pub tab_bar: TabBarNavRects,
    /// Back button in the SceneBar when `jump_back` is non-empty.
    pub jump_back_rect: Option<Rect>,
    /// Forward button in the SceneBar when `jump_forward` is non-empty.
    pub jump_forward_rect: Option<Rect>,
    /// Clickable rects for every visible `|link|` (`(link_index, Rect)`).
    pub link_rects: Vec<(usize, Rect)>,
}

/// What the Help scene needs to paint itself.
pub(crate) struct HelpSceneProps<'a> {
    pub state: &'a mut HelpReferenceState,
    pub tab_bar: Option<TabBarProps<'a>>,
    pub lifecycle_status: Option<&'a str>,
}

/// Footer band height: one breathing row plus the hint/search row.
const HELP_FOOTER_ROWS: u16 = 2;

/// Paint the Vim-style hyperlinked Help tab and return mounted rects.
pub(crate) fn draw_help_scene(
    frame: &mut Frame,
    props: HelpSceneProps<'_>,
    theme: &Theme,
) -> HelpSceneRects {
    let HelpSceneProps {
        state,
        tab_bar,
        lifecycle_status,
    } = props;

    let fallback_ctx = PaletteContext::default();
    let snapshot = state.snapshot.as_ref().unwrap_or(&fallback_ctx);

    // Pre-compute scene context before building the skeleton so the SceneBar
    // shows the current `*section*` tag and jump trail.
    let active_tag = state.section_tag_at_scroll();
    let trail = build_jump_trail(state, &active_tag);
    let context = if !state.query.is_empty() {
        format!("*{active_tag}*  /{}", state.query)
    } else {
        trail
    };
    let (scene_context, context_warn) = match lifecycle_status.map(str::trim) {
        Some(status) if !status.is_empty() => (Some(status), true),
        _ => (Some(context.as_str()), false),
    };

    let head = SceneHead {
        tab_bar,
        hints: Some(ViewHints {
            kind: SceneKind::Help,
            agent: None,
            context: scene_context,
            context_warn,
            breadcrumbs: None,
            can_back: !state.jump_back.is_empty(),
            can_forward: !state.jump_forward.is_empty(),
        }),
        thread_context: None,
    };
    let skeleton = draw_scene_frame(frame, head, HELP_FOOTER_ROWS, theme);
    let body = skeleton.body;
    let footer = Rect {
        y: skeleton.footer.y.saturating_add(HELP_FOOTER_ROWS - 1),
        height: 1,
        ..skeleton.footer
    };

    // Reserve 2-column horizontal inset matching the transcript & SceneBar.
    let inset = nuo_ui_primitives::design::TRANSCRIPT_H_INSET;
    let inner_body = if body.width > inset.saturating_mul(2).saturating_add(8) {
        Rect::new(
            body.x.saturating_add(inset),
            body.y,
            body.width.saturating_sub(inset.saturating_mul(2)),
            body.height,
        )
    } else {
        body
    };

    // Reserve 1 column on the right for the scrollbar when needed.
    let text_w = inner_body.width.saturating_sub(1).max(16) as usize;
    let doc = build_help_document(
        snapshot,
        text_w,
        theme,
        HelpVisualState {
            focused_link: state.focused_link,
            hover_link: state.hover_link,
            search_query: &state.query,
        },
    );

    // Sync document indices back onto `HelpReferenceState` so keyboard and mouse
    // actions resolve against the exact frame just built.
    state.total_lines = doc.lines.len();
    state.link_count = doc.links.len();
    state.links = doc
        .links
        .iter()
        .map(|l| (l.line, l.target.clone()))
        .collect();
    state.tags = doc.tags.clone();
    state.section_anchors = doc.section_anchors.clone();
    state.search_matches = doc.search_lines(&state.query);
    if !state.search_matches.is_empty() {
        state.search_match_idx = state.search_match_idx.min(state.search_matches.len() - 1);
    } else {
        state.search_match_idx = 0;
    }

    if state.link_count == 0 {
        state.focused_link = None;
    } else if let Some(idx) = state.focused_link {
        state.focused_link = Some(idx.min(state.link_count - 1));
    }

    state.body_height = inner_body.height;
    let body_h = inner_body.height as usize;
    let max_scroll = state.total_lines.saturating_sub(body_h);

    if state.follow_focus {
        if let Some(link_idx) = state.focused_link
            && let Some(link) = doc.links.get(link_idx)
        {
            if link.line < state.scroll {
                state.scroll = link.line;
            } else if body_h > 0 && link.line >= state.scroll.saturating_add(body_h) {
                state.scroll = link.line + 1 - body_h;
            }
        }
        state.follow_focus = false;
    }
    state.scroll = state.scroll.min(max_scroll);
    state.current_tag = state.section_tag_at_scroll();

    // If the focused link drifted off-screen after manual scrolling, snap focus
    // to the first visible link so Enter always jumps to a link on screen.
    if body_h > 0 && !doc.links.is_empty() {
        let vis_start = state.scroll;
        let vis_end = state.scroll.saturating_add(body_h);
        let focus_visible = state
            .focused_link
            .and_then(|idx| doc.links.get(idx))
            .is_some_and(|l| l.line >= vis_start && l.line < vis_end);
        if !focus_visible
            && let Some(first_vis) = doc
                .links
                .iter()
                .find(|l| l.line >= vis_start && l.line < vis_end)
        {
            state.focused_link = Some(first_vis.index);
        }
    }

    // Paint visible lines and collect clickable link rects.
    let mut link_rects = Vec::new();
    let vis_start = state.scroll;
    let vis_end = state.scroll.saturating_add(body_h).min(doc.lines.len());
    for (row, line) in doc.lines[vis_start..vis_end].iter().enumerate() {
        let row_y = inner_body.y.saturating_add(row as u16);
        let rect = Rect::new(inner_body.x, row_y, inner_body.width.saturating_sub(1), 1);
        frame.render_widget(&mut graticule::Paragraph::new(line.clone()), rect);
    }

    for link in &doc.links {
        if link.line >= vis_start && link.line < vis_end {
            let row_y = inner_body.y.saturating_add((link.line - vis_start) as u16);
            let x = inner_body.x.saturating_add(link.col_start);
            let w = link.col_end.saturating_sub(link.col_start);
            if w > 0 && x < inner_body.right() {
                let clipped_w = w.min(inner_body.right().saturating_sub(x));
                link_rects.push((link.index, Rect::new(x, row_y, clipped_w, 1)));
            }
        }
    }

    draw_scrollbar(frame, inner_body, state.scroll, max_scroll, theme);

    // Footer: live `/` search bar while searching, else responsive Vim hints.
    if state.searching {
        draw_search_footer(frame, footer, state, theme);
    } else {
        draw_hint_footer(frame, footer, state, theme);
    }

    rects(skeleton, inner_body, link_rects)
}

fn build_jump_trail(state: &HelpReferenceState, active_tag: &str) -> String {
    if state.jump_back.is_empty() {
        return format!("*{active_tag}*");
    }
    let sep = nuo_ui_primitives::design::JOIN_BREADCRUMB;
    // Show at most the last two ancestors + current tag so the SceneBar stays crisp.
    let mut parts: Vec<String> = state
        .jump_back
        .iter()
        .rev()
        .take(2)
        .rev()
        .map(|p| format!("*{}*", p.tag))
        .collect();
    parts.push(format!("*{active_tag}*"));
    parts.join(sep)
}

fn draw_search_footer(frame: &mut Frame, footer: Rect, state: &HelpReferenceState, theme: &Theme) {
    let inset = nuo_ui_primitives::design::TRANSCRIPT_H_INSET as usize;
    let match_info = if state.query.trim().is_empty() {
        String::new()
    } else if state.search_matches.is_empty() {
        "  [0 matches]".to_string()
    } else {
        format!(
            "  [{}/{}]",
            state.search_match_idx + 1,
            state.search_matches.len()
        )
    };
    let line = Line::from(vec![
        Span::raw(" ".repeat(inset)),
        Span::styled(
            "/",
            Style::default()
                .fg(theme.brand())
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(format!("{}█", state.query), Style::default().fg(theme.fg())),
        Span::styled(match_info, Style::default().fg(theme.muted())),
        Span::styled(
            "  Enter confirm  Esc cancel",
            Style::default().fg(theme.muted()),
        ),
    ]);
    frame.render_widget(
        &mut graticule::Paragraph::new(line).style(Style::default().bg(theme.panel())),
        footer,
    );
}

fn draw_hint_footer(frame: &mut Frame, footer: Rect, state: &HelpReferenceState, theme: &Theme) {
    let mut hints = Vec::with_capacity(6);
    if state.link_count > 0 {
        hints.push(FooterHint::secondary("Tab", "links"));
        hints.push(FooterHint::primary("Enter", "jump"));
    }
    if !state.jump_back.is_empty() {
        hints.push(FooterHint::primary("Ctrl-o", "back"));
    }
    if !state.jump_forward.is_empty() {
        hints.push(FooterHint::secondary("]", "forward"));
    }
    if !state.query.is_empty() {
        hints.push(FooterHint::secondary("n/N", "match"));
    } else {
        hints.push(FooterHint::secondary("/", "search"));
    }
    let esc = if !state.query.is_empty() {
        "clear"
    } else {
        "close"
    };
    hints.push(FooterHint::always("Esc", esc));

    while hints.len() > 1 && footer_overflows(&hints, footer.width as usize) {
        let drop = hints
            .iter()
            .position(|h| h.priority == FooterPriority::Secondary)
            .unwrap_or(0);
        hints.remove(drop);
    }
    render_modal_footer(frame, footer, &hints, theme);
}

fn rects(skeleton: SceneSkeleton, body: Rect, link_rects: Vec<(usize, Rect)>) -> HelpSceneRects {
    HelpSceneRects {
        area: skeleton.area,
        body,
        tab_bar_rect: skeleton.tab_bar,
        tab_bar: skeleton.tab_bar_nav,
        jump_back_rect: skeleton.scene_nav.back,
        jump_forward_rect: skeleton.scene_nav.forward,
        link_rects,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;
    use crate::shell::palette::PaletteContext;

    fn state() -> HelpReferenceState {
        HelpReferenceState {
            snapshot: Some(PaletteContext::default()),
            focused_link: Some(0),
            current_tag: "nuo-help".to_string(),
            ..Default::default()
        }
    }

    fn screen(terminal: &graticule::TestTerminal) -> String {
        let buf = terminal.buffer();
        let area = buf.area();
        let mut out = String::new();
        for y in 0..area.height {
            let mut row = String::new();
            for x in 0..area.width {
                if let Some(cell) = buf.get(x, y) {
                    row.push_str(cell.symbol.as_str());
                }
            }
            out.push_str(row.trim_end());
            out.push('\n');
        }
        out
    }

    #[test]
    fn help_tab_paints_vim_manual_at_floor_and_wide_with_clickable_links() {
        for (w, h) in [(44, 12), (120, 40)] {
            let mut terminal = graticule::TestTerminal::new(w, h);
            let mut st = state();
            let mut rects = HelpSceneRects::default();
            terminal.draw(|f| {
                rects = draw_help_scene(
                    f,
                    HelpSceneProps {
                        state: &mut st,
                        tab_bar: None,
                        lifecycle_status: None,
                    },
                    &Theme::default(),
                );
            });
            let text = screen(&terminal);
            assert!(text.contains("NUO REFERENCE MANUAL"), "{w}x{h}: {text}");
            assert!(text.contains("*nuo-help*"), "{w}x{h}: {text}");
            assert!(
                !rects.link_rects.is_empty(),
                "{w}x{h}: visible links mounted"
            );
            assert!(st.tags.contains_key("keybindings"), "{w}x{h}");
            assert!(st.tags.contains_key("slash-commands"), "{w}x{h}");
            assert!(!text.contains('\u{00B7}'), "{w}x{h}: {text}");
        }
    }

    #[test]
    fn help_tab_search_footer_renders_match_count() {
        let mut terminal = graticule::TestTerminal::new(100, 30);
        let mut st = state();
        st.searching = true;
        st.query = "Room".to_string();
        terminal.draw(|f| {
            let _ = draw_help_scene(
                f,
                HelpSceneProps {
                    state: &mut st,
                    tab_bar: None,
                    lifecycle_status: None,
                },
                &Theme::default(),
            );
        });
        let text = screen(&terminal);
        assert!(!st.search_matches.is_empty());
        assert!(text.contains("/Room"), "{text}");
    }
}

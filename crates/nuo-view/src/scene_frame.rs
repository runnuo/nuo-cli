//! The single vertical skeleton every full-screen scene is composed on.
//!
//! Every scene — the thread transcript, the empty desk, the dashboard, the
//! settings center, the help reference, the command log, the diff viewer —
//! shares one topology (`[INV-HEAD-09]`):
//!
//! ```text
//! ┌──────────────────────────────────────────────────────┐
//! │ TabBar                                               │  row 0 (when present)
//! ├──────────────────────────────────────────────────────┤
//! │ SceneBar                                             │  row 1 (when present)
//! ├──────────────────────────────────────────────────────┤
//! │                                                      │
//! │                        Body                          │  adaptive
//! │                                                      │
//! ├──────────────────────────────────────────────────────┤
//! │ Scene footer band (optional)                         │  `footer_rows`
//! ├──────────────────────────────────────────────────────┤
//! │ Client bar (owned and painted by the shell)          │  terminal's last row
//! └──────────────────────────────────────────────────────┘
//! ```
//!
//! A scene never splits the terminal itself. It hands this module its head
//! projection ([`SceneHead`]) and the number of rows its own footer band needs
//! ([`draw_scene_frame`]), and paints only the body (plus whatever its footer
//! band holds). That is what makes the geometry — starting at the terminal's
//! top edge, with no stray row above the TabBar, and ending flush above the
//! global client bar — a property of the frame rather than a convention each
//! scene re-implements by hand.
//!
//! The skeleton always reserves the terminal's last row
//! (`VIEWPORT_BOTTOM_MARGIN`) for the global client bar. A scene's own footer
//! band ends at that row, so the client bar never overlaps scene chrome and no
//! scene has to remember the margin.

use graticule_canvas::{
    Block as RtBlock, Clear, Constraint, Direction, Frame, Layout, Rect, Style,
};

use nuo_ui_primitives::Theme;
use nuo_ui_primitives::design::PAGE_HEADER_ROWS;
use nuo_ui_primitives::primitives::VIEWPORT_BOTTOM_MARGIN;

use crate::view_header::{
    SceneNavRects, TabBarNavRects, TabBarProps, ThreadContext, ViewHints, draw_scene_bar,
    draw_tab_bar,
};

/// The head-band projection a scene supplies to [`draw_scene_frame`].
#[derive(Clone, Copy, Debug, Default)]
pub struct SceneHead<'a> {
    /// Tier 1: the client-global TabBar.
    pub tab_bar: Option<TabBarProps<'a>>,
    /// Tier 2: this scene's row (scene label, context, navigation).
    pub hints: Option<ViewHints<'a>>,
    /// Thread governance context; rendered by the Thread scene row only.
    pub thread_context: Option<ThreadContext<'a>>,
}

impl SceneHead<'_> {
    /// Rows occupied by the head band (`0..=PAGE_HEADER_ROWS`).
    ///
    /// A missing tier collapses its row, so the rows below it move up —
    /// matching the head-band placement split in [`draw_scene_frame`].
    pub fn rows(&self) -> u16 {
        u16::from(self.tab_bar.is_some()) + u16::from(self.hints.is_some())
    }

    /// The scene surface left beneath the head band, above the global client
    /// bar.
    ///
    /// A scene measures adaptive chrome (for example the chat composer's capped
    /// height) against this rect before calling [`draw_scene_frame`].
    pub fn content_rect(&self, frame_area: Rect) -> Rect {
        let area = scene_area(frame_area);
        let head_rows = self.rows().min(area.height);
        Rect {
            y: area.y.saturating_add(head_rows),
            height: area.height.saturating_sub(head_rows),
            ..area
        }
    }
}

/// The scene surface: the terminal area minus the global client-bar row.
pub fn scene_area(frame_area: Rect) -> Rect {
    Rect {
        height: frame_area.height.saturating_sub(VIEWPORT_BOTTOM_MARGIN),
        ..frame_area
    }
}

/// The rects carved — and the head band painted — by [`draw_scene_frame`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SceneSkeleton {
    /// The whole scene surface: the terminal area minus the client-bar row.
    pub area: Rect,
    /// Tier 1 paint rect, when a TabBar was supplied.
    pub tab_bar: Option<Rect>,
    /// Tier 2 paint rect, when a SceneBar was supplied.
    pub scene_bar: Option<Rect>,
    /// The adaptive body between the head band and the scene footer band.
    pub body: Rect,
    /// The scene footer band (zero height when the scene declares none).
    pub footer: Rect,
    /// Hit-test rects produced by the Tier-1 TabBar.
    pub tab_bar_nav: TabBarNavRects,
    /// Hit-test rects produced by the Tier-2 SceneBar.
    pub scene_nav: SceneNavRects,
}

/// Clear and fill the frame, paint the head band, and carve the scene surface
/// into body and footer bands.
///
/// `footer_rows` is the scene's own footer band height — the rows it reserves
/// below the body for its footer content and any breathing row it wants above
/// that content. The band is clamped to the space left beneath the head band,
/// so a too-tall footer can never draw over the head band or the client bar.
pub fn draw_scene_frame(
    frame: &mut Frame,
    head: SceneHead<'_>,
    footer_rows: u16,
    theme: &Theme,
) -> SceneSkeleton {
    let full = frame.area();
    frame.render_widget(&mut Clear::default(), full);
    frame.render_widget(
        &mut RtBlock::default().style(Style::default().bg(theme.surface())),
        full,
    );

    let area = scene_area(full);
    let tab_rows = u16::from(head.tab_bar.is_some());
    let scene_rows = u16::from(head.hints.is_some());
    debug_assert!(
        tab_rows + scene_rows <= PAGE_HEADER_ROWS,
        "the head band is at most {PAGE_HEADER_ROWS} rows"
    );
    let footer_rows = footer_rows.min(area.height.saturating_sub(tab_rows + scene_rows));
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(tab_rows),
            Constraint::Length(scene_rows),
            Constraint::Min(0),
            Constraint::Length(footer_rows),
        ])
        .split(area);

    let tab_bar = head.tab_bar.as_ref().map(|_| chunks[0]);
    let tab_bar_nav = match (head.tab_bar.as_ref(), tab_bar) {
        (Some(bar), Some(rect)) => draw_tab_bar(frame, rect, bar, theme),
        _ => TabBarNavRects::default(),
    };
    let scene_bar = head.hints.as_ref().map(|_| chunks[1]);
    let scene_nav = match (head.hints.as_ref(), scene_bar) {
        (Some(hints), Some(rect)) => {
            draw_scene_bar(frame, rect, hints, head.thread_context.as_ref(), theme)
        }
        _ => SceneNavRects::default(),
    };

    SceneSkeleton {
        area,
        tab_bar,
        scene_bar,
        body: chunks[2],
        footer: chunks[3],
        tab_bar_nav,
        scene_nav,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use crate::view_header::SceneKind;

    fn draw(width: u16, height: u16, head: SceneHead<'_>, footer_rows: u16) -> SceneSkeleton {
        let mut terminal = graticule_canvas::TestTerminal::new(width, height);
        let mut skeleton = SceneSkeleton::default();
        terminal.draw(|frame| {
            skeleton = draw_scene_frame(frame, head, footer_rows, &Theme::default());
        });
        skeleton
    }

    #[test]
    fn the_head_starts_at_the_terminal_top_edge() {
        let head = SceneHead {
            tab_bar: Some(TabBarProps::default()),
            hints: Some(ViewHints::simple(SceneKind::Dashboard)),
            thread_context: None,
        };
        let skeleton = draw(80, 24, head, 0);
        assert_eq!(skeleton.area.y, 0, "the scene starts at the top edge");
        assert_eq!(skeleton.area.height, 23, "one row is the client bar");
        assert_eq!(skeleton.tab_bar.map(|r| r.y), Some(0));
        assert_eq!(skeleton.scene_bar.map(|r| r.y), Some(1));
        assert_eq!(skeleton.body.y, 2, "the body begins right below the head");
        assert_eq!(skeleton.body.height, 21);
        assert_eq!(skeleton.footer.height, 0);
    }

    #[test]
    fn a_footer_band_sits_flush_above_the_client_bar() {
        let head = SceneHead {
            tab_bar: Some(TabBarProps::default()),
            hints: Some(ViewHints::simple(SceneKind::CommandLog)),
            thread_context: None,
        };
        let skeleton = draw(80, 24, head, 2);
        assert_eq!(skeleton.footer.height, 2);
        assert_eq!(skeleton.footer.bottom(), skeleton.area.bottom());
        assert_eq!(skeleton.body.bottom(), skeleton.footer.y);
        assert_eq!(
            skeleton.area.bottom() + VIEWPORT_BOTTOM_MARGIN,
            24,
            "the client bar keeps its own last row"
        );
    }

    #[test]
    fn a_hidden_head_tier_collapses_its_row() {
        let head = SceneHead {
            tab_bar: None,
            hints: Some(ViewHints::simple(SceneKind::Help)),
            thread_context: None,
        };
        let skeleton = draw(80, 24, head, 0);
        assert_eq!(skeleton.tab_bar, None);
        assert_eq!(skeleton.scene_bar.map(|r| r.y), Some(0));
        assert_eq!(skeleton.body.y, 1);
    }

    #[test]
    fn an_oversized_footer_can_never_overlap_the_head_band_or_client_bar() {
        let head = SceneHead {
            tab_bar: Some(TabBarProps::default()),
            hints: Some(ViewHints::simple(SceneKind::Settings)),
            thread_context: None,
        };
        let skeleton = draw(80, 24, head, 500);
        assert_eq!(skeleton.body.height, 0);
        assert_eq!(skeleton.footer.y, 2);
        assert_eq!(skeleton.footer.bottom(), skeleton.area.bottom());
    }

    #[test]
    fn content_rect_matches_the_body_plus_footer_surface() {
        let head = SceneHead {
            tab_bar: Some(TabBarProps::default()),
            hints: Some(ViewHints::simple(SceneKind::Thread)),
            thread_context: None,
        };
        let frame_area = Rect::new(0, 0, 80, 24);
        let content = head.content_rect(frame_area);
        let skeleton = draw(80, 24, head, 2);
        assert_eq!(content.y, skeleton.body.y);
        assert_eq!(content.bottom(), skeleton.area.bottom());
        assert_eq!(
            content.height,
            skeleton.body.height + skeleton.footer.height
        );
    }
}

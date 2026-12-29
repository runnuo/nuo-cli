//! The browser-style Blank Tab (`SceneKind::Blank` / `TabKind::Blank(_)`).
//!
//! Cold bare launch, `+` / `Alt-t`, and closing the last tab all land on a
//! Blank Tab so the client always holds a real tab pill in the Tier 1 strip.
//! Beneath the wordmark sit four interactive launch options:
//!
//! 1. **Start conversation** — opens a fresh thread reusing the last
//!    conversation mode (agent/role, room, safety posture, and workspace binding
//!    using the CLI startup workspace when that mode requires one).
//! 2. **Threads** — opens the saved threads picker (`Alt-s`).
//! 3. **Settings** — replaces this blank tab with (or focuses) Settings (`Alt-,`).
//! 4. **Help** — replaces this blank tab with (or focuses) the Vim-style
//!    hyperlinked Help manual tab (`F1`).

use graticule::{Frame, Rect};

use crate::shell::render::Theme;
use nuo_ui_primitives::components::footer::{FooterHint, FooterPriority, footer_overflows};
use nuo_ui_primitives::primitives::render_modal_footer;
use nuo_view::landing::{
    BlankLandingProps, BlankOption, CarouselKeys, HomeActivity, LandingGuidance, draw_blank_landing,
};
use nuo_view::scene_frame::{SceneHead, draw_scene_frame};
use nuo_view::view_header::{SceneKind, TabBarNavRects, TabBarProps, ViewHints};

/// The fixed number of launch options displayed beneath the wordmark.
pub(crate) const BLANK_OPTION_COUNT: usize = 4;

/// Which Blank Tab launch option an index selects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BlankAction {
    StartConversation,
    Threads,
    Settings,
    Help,
}

impl BlankAction {
    pub(crate) fn from_index(index: usize) -> Option<Self> {
        match index {
            0 => Some(Self::StartConversation),
            1 => Some(Self::Threads),
            2 => Some(Self::Settings),
            3 => Some(Self::Help),
            _ => None,
        }
    }
}

/// Rects the Blank Tab reports so pointer targets can be mounted.
#[derive(Debug, Clone, Default)]
pub struct HomeSceneRects {
    pub area: Rect,
    /// The painted strip row (a paint rect, not a hit target).
    pub tab_bar_rect: Option<Rect>,
    /// Every hit target the strip placed, unflattened.
    pub tab_bar: TabBarNavRects,
    /// Clickable rects for each visible launch option (`0..4`).
    pub option_rects: Vec<(usize, Rect)>,
}

/// Live shortcut labels displayed on the Blank Tab options.
#[derive(Debug, Clone, Default)]
pub(crate) struct BlankShortcuts {
    pub threads: Option<String>,
    pub settings: Option<String>,
    pub help: Option<String>,
}

/// What the Blank Tab needs to paint itself.
pub(crate) struct HomeSceneProps<'a> {
    pub logo: Option<&'a [String]>,
    pub guidance: LandingGuidance,
    /// Counts of background threads needing attention / running / failed.
    pub activity: HomeActivity,
    pub carousel_keys: &'a CarouselKeys,
    /// Summary of the last conversation mode shown on Option 1.
    pub last_mode_summary: &'a str,
    /// Detail line shown on Option 2 (Threads).
    pub threads_detail: &'a str,
    /// Live shortcut labels for options 2–4.
    pub shortcuts: &'a BlankShortcuts,
    /// Currently selected option index (`0..4`).
    pub selected: usize,
    /// Currently hovered option index (`0..4`), if any.
    pub hovered: Option<usize>,
    /// The startup workspace context shown in the SceneBar.
    pub context: Option<&'a str>,
    pub lifecycle_status: Option<&'a str>,
    pub tab_bar: Option<TabBarProps<'a>>,
}

/// The Blank Tab's footer band: one hint row above the global client bar.
const BLANK_FOOTER_ROWS: u16 = 1;

/// Paint the Blank Tab and return the rects the caller mounts.
pub(crate) fn draw_home_scene(
    frame: &mut Frame,
    props: HomeSceneProps<'_>,
    theme: &Theme,
) -> HomeSceneRects {
    let HomeSceneProps {
        logo,
        guidance,
        activity,
        carousel_keys,
        last_mode_summary,
        threads_detail,
        shortcuts,
        selected,
        hovered,
        context,
        lifecycle_status,
        tab_bar,
    } = props;

    let (scene_context, context_warn) = match lifecycle_status.map(str::trim) {
        Some(status) if !status.is_empty() => (Some(status), true),
        _ => (context, false),
    };
    let head = SceneHead {
        tab_bar,
        hints: Some(ViewHints {
            kind: SceneKind::Blank,
            agent: None,
            context: scene_context,
            context_warn,
            breadcrumbs: None,
            can_back: false,
            can_forward: false,
        }),
        thread_context: None,
    };
    let skeleton = draw_scene_frame(frame, head, BLANK_FOOTER_ROWS, theme);

    let options = [
        BlankOption {
            key: "1",
            title: "Start conversation",
            detail: last_mode_summary,
            shortcut: Some("Enter"),
        },
        BlankOption {
            key: "2",
            title: "Threads",
            detail: threads_detail,
            shortcut: shortcuts.threads.as_deref(),
        },
        BlankOption {
            key: "3",
            title: "Settings",
            detail: "Theme, components and plugins",
            shortcut: shortcuts.settings.as_deref(),
        },
        BlankOption {
            key: "4",
            title: "Help",
            detail: "Interactive manual and shortcuts",
            shortcut: shortcuts.help.as_deref(),
        },
    ];

    let option_rects = draw_blank_landing(
        frame,
        skeleton.body,
        BlankLandingProps {
            logo,
            guidance,
            activity,
            carousel_keys,
            options: &options,
            selected: selected.min(BLANK_OPTION_COUNT - 1),
            hovered,
        },
        theme,
    );

    let mut hints = vec![
        FooterHint::secondary("↑↓", "select"),
        FooterHint::always("Enter", "open"),
        FooterHint::secondary("1-4", "quick launch"),
    ];
    while hints.len() > 1 && footer_overflows(&hints, skeleton.footer.width as usize) {
        let drop = hints
            .iter()
            .position(|h| h.priority == FooterPriority::Secondary)
            .unwrap_or(0);
        hints.remove(drop);
    }
    render_modal_footer(frame, skeleton.footer, &hints, theme);

    HomeSceneRects {
        area: skeleton.area,
        tab_bar_rect: skeleton.tab_bar,
        tab_bar: skeleton.tab_bar_nav,
        option_rects,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use nuo_view::landing::{CarouselKeys, HomeActivity};
    use nuo_view::view_header::{TabBarItem, TabBarProps, TabStatus};

    fn screen(terminal: &graticule::TestTerminal) -> String {
        let buffer = terminal.buffer();
        let (w, h) = buffer.size();
        let mut out = String::new();
        for y in 0..h {
            for x in 0..w {
                out.push_str(buffer.get(x, y).unwrap().symbol.as_str());
            }
            out.push('\n');
        }
        out
    }

    fn paint(width: u16, height: u16) -> (String, HomeSceneRects) {
        let mut terminal = graticule::TestTerminal::new(width, height);
        let keys = CarouselKeys::default();
        let shortcuts = BlankShortcuts {
            threads: Some("Alt-s".to_string()),
            settings: Some("Alt-,".to_string()),
            help: Some("F1".to_string()),
        };
        let tab_items = [TabBarItem::with_status("new tab", TabStatus::Idle)];
        let activity = HomeActivity {
            attention: 1,
            running: 0,
            failed: 0,
        };
        let mut rects = HomeSceneRects::default();
        terminal.draw(|f| {
            rects = draw_home_scene(
                f,
                HomeSceneProps {
                    logo: None,
                    guidance: LandingGuidance::Tour,
                    activity,
                    carousel_keys: &keys,
                    last_mode_summary: "Developer  ~/projects/nuo",
                    threads_detail: "Browse or resume saved threads",
                    shortcuts: &shortcuts,
                    selected: 0,
                    hovered: None,
                    context: Some("~/projects/nuo"),
                    lifecycle_status: None,
                    tab_bar: Some(TabBarProps {
                        items: &tab_items,
                        active_tab: 0,
                        ..Default::default()
                    }),
                },
                &Theme::default(),
            );
        });
        (screen(&terminal), rects)
    }

    #[test]
    fn blank_tab_paints_tab_pill_logo_fleet_and_four_options() {
        let (text, rects) = paint(100, 30);
        let first_row = text.lines().next().unwrap_or("");
        assert!(
            first_row.contains("new tab") && first_row.contains('+'),
            "blank tab pill and + sit in row 0: {first_row:?}"
        );
        assert!(
            text.contains("~/projects/nuo"),
            "workspace context is painted: {text}"
        );
        assert!(text.contains("___"), "the brand is painted: {text}");
        assert!(text.contains("1 waiting on you"), "{text}");
        assert!(text.contains("Start conversation"), "{text}");
        assert!(text.contains("Threads"), "{text}");
        assert!(text.contains("Settings"), "{text}");
        assert!(text.contains("Help"), "{text}");
        assert_eq!(rects.option_rects.len(), 4);
        assert!(!text.contains('\u{00B7}'), "no banned separator: {text}");
    }

    #[test]
    fn blank_tab_paints_all_options_at_floor_geometry() {
        let width = nuo_ui_primitives::design::MIN_TERMINAL_COLS;
        let height = nuo_ui_primitives::design::MIN_TERMINAL_ROWS;
        let (text, rects) = paint(width, height);
        assert_eq!(text.lines().count() as u16, height);
        assert_eq!(rects.option_rects.len(), 4);
        assert!(text.contains("Start conversation"), "{text}");
        assert!(text.contains("Help"), "{text}");
        assert!(!text.contains('\u{00B7}'), "{text}");
    }

    #[test]
    fn degraded_server_replaces_workspace_in_scene_bar() {
        let keys = CarouselKeys::default();
        let shortcuts = BlankShortcuts::default();
        let tab_items = [TabBarItem::with_status("new tab", TabStatus::Idle)];
        let mut terminal = graticule::TestTerminal::new(100, 30);
        terminal.draw(|f| {
            let _ = draw_home_scene(
                f,
                HomeSceneProps {
                    logo: None,
                    guidance: LandingGuidance::ServerPhase(nuo_protocol::ServerPhase::Draining {
                        reason: Some("SIGTERM".into()),
                    }),
                    activity: HomeActivity::default(),
                    carousel_keys: &keys,
                    last_mode_summary: "Developer",
                    threads_detail: "Browse or resume saved threads",
                    shortcuts: &shortcuts,
                    selected: 0,
                    hovered: None,
                    context: Some("~/projects/nuo"),
                    lifecycle_status: Some("server shutting down…"),
                    tab_bar: Some(TabBarProps {
                        items: &tab_items,
                        active_tab: 0,
                        ..Default::default()
                    }),
                },
                &Theme::default(),
            );
        });
        let text = screen(&terminal);
        assert!(text.contains("server shutting down"), "{text}");
        assert!(!text.contains("~/projects/nuo"), "{text}");
    }
}

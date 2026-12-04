//! The empty desk.
//!
//! `SceneKind::Home` is what the client stands in when it holds no tab at all.
//! It is not a workspace and not a tab: it has no thread, so it has no
//! composer, no transcript, no caret, and no model bar — the same shape as
//! `Dashboard`, `Settings`, and `Help`, which is a capability the scene declares
//! (`SceneKind::is_chat_pane`) rather than a flag this module toggles.
//!
//! The body is the project stage every full-screen scene shares: the same head
//! band, the same wordmark source, and the same readiness ladder a fresh
//! thread's first frame uses ([`nuo_view::landing`]). What differs is the
//! **subject** — the desk teaches workspace verbs and reports the threads it is
//! not showing, because closing the last tab also closed the tab strip, and the
//! strip was the only surface on which a background thread could ask for a
//! human (`[INV-HOME-05]`).
//!
//! There is deliberately no footer row of keycaps: the carousel is the desk's
//! one chord-teaching surface, and every desk verb is a global command the
//! palette already lists. A second, static copy would be the same fact printed
//! twice — and would be the copy that goes stale first.

use graticule::{Constraint, Direction, Frame, Layout, Rect, Style};

use crate::shell::render::{Theme, draw_scene_bar, draw_tab_bar};
use nuo_ui_primitives::primitives::viewport_rect;
use nuo_view::landing::{HeroProps, HeroSubject, LandingGuidance, draw_landing_hero};
use nuo_view::view_header::{SceneKind, TabBarNavRects, TabBarProps, ViewHints};

/// Rects the scene reports so pointer targets can be mounted.
///
/// The body holds no interactive target: the desk's affordances are the strip's
/// own `+` and help portal, both of which are reported by [`TabBarNavRects`].
#[derive(Debug, Clone, Default)]
pub struct HomeSceneRects {
    pub area: Rect,
    /// The painted strip row (a paint rect, not a hit target).
    pub tab_bar_rect: Option<Rect>,
    /// Every hit target the strip placed, unflattened: a scene that paints the
    /// strip forwards it verbatim rather than re-projecting ten fields.
    pub tab_bar: TabBarNavRects,
}

/// What the desk needs to paint itself.
pub(crate) struct HomeSceneProps<'a> {
    pub logo: Option<&'a [String]>,
    pub guidance: LandingGuidance,
    /// Counts of the threads the desk cannot show, from the monitor projection.
    pub activity: nuo_view::landing::HomeActivity,
    pub carousel_index: usize,
    pub carousel_keys: &'a nuo_view::landing::CarouselKeys,
    /// The project context for the scene bar: where this desk lives.
    pub context: Option<&'a str>,
    pub lifecycle_status: Option<&'a str>,
    pub tab_bar: Option<TabBarProps<'a>>,
}

/// Paint the empty desk and return the rects the caller mounts.
pub(crate) fn draw_home_scene(
    frame: &mut Frame,
    props: HomeSceneProps<'_>,
    theme: &Theme,
) -> HomeSceneRects {
    let HomeSceneProps {
        logo,
        guidance,
        activity,
        carousel_index,
        carousel_keys,
        context,
        lifecycle_status,
        tab_bar,
    } = props;

    frame.render_widget(&mut graticule::Clear::default(), frame.area());
    frame.render_widget(
        &mut graticule::Block::default().style(Style::default().bg(theme.app_bg)),
        frame.area(),
    );

    let full = frame.area();
    let area = viewport_rect(frame);
    // The head band matches every other full-screen scene exactly, so
    // entering or leaving the desk never reflows the strip the user is aiming
    // at. The body takes the rest: there is no footer, because the desk has no
    // surface-local verbs to advertise.
    let rows_area = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(2),                                   // head band
            Constraint::Min(1),                                      // body
            Constraint::Length(if area.height > 8 { 1 } else { 0 }), // margin
        ])
        .split(area);
    let head = Rect {
        x: full.x,
        width: full.width,
        ..rows_area[0]
    };
    let body = rows_area[1];

    let tab_rects = match tab_bar.as_ref() {
        Some(bar) => draw_tab_bar(frame, Rect { height: 1, ..head }, bar, theme),
        None => TabBarNavRects::default(),
    };
    // A degraded client or server outranks the project name: the desk's body
    // already states readiness, and the scene bar repeats it in the head band so
    // a desk whose server is draining or reloading never reads as a healthy,
    // merely-empty workspace (the same rule `Settings` applies).
    let (scene_context, context_warn) = match lifecycle_status.map(str::trim) {
        Some(status) if !status.is_empty() => (Some(status), true),
        _ => (context, false),
    };
    draw_scene_bar(
        frame,
        Rect {
            y: head.y.saturating_add(1),
            height: 1,
            ..head
        },
        &ViewHints {
            kind: SceneKind::Home,
            role: None,
            // The desk's context is the project it belongs to, not a thread.
            context: scene_context,
            context_warn,
            breadcrumbs: None,
            can_back: false,
            can_forward: false,
        },
        None,
        theme,
    );

    // The hero centers itself inside the band; the desk gives it the whole body
    // because there is no footer row to reserve.
    draw_landing_hero(
        frame,
        body,
        HeroProps {
            logo,
            subject: HeroSubject::Desk(activity),
            guidance,
            carousel_index,
            carousel_keys,
        },
        theme,
    );

    HomeSceneRects {
        area,
        tab_bar_rect: Some(Rect { height: 1, ..head }),
        tab_bar: tab_rects,
    }
}

#[cfg(test)]
mod tests {
    //! The painted-row assertions the `NOT_GALLERIED` ledger entry points at:
    //! the desk's inputs are live projections (`LandingGuidance`, the resolved
    //! keymap, the monitor's `HomeActivity`), so it is verified here rather than
    //! by a synthesized gallery fixture.

    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use nuo_view::landing::{CarouselKeys, HomeActivity};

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

    fn paint(width: u16, height: u16) -> String {
        let mut terminal = graticule::TestTerminal::new(width, height);
        let keys = CarouselKeys::default();
        let activity = HomeActivity {
            attention: 1,
            running: 0,
            failed: 0,
        };
        terminal.draw(|f| {
            let _ = draw_home_scene(
                f,
                HomeSceneProps {
                    logo: None,
                    guidance: LandingGuidance::Tour,
                    activity,
                    carousel_index: 0,
                    carousel_keys: &keys,
                    context: Some("~/projects/nuo"),
                    lifecycle_status: None,
                    tab_bar: Some(nuo_view::view_header::TabBarProps::default()),
                },
                &Theme::default(),
            );
        });
        screen(&terminal)
    }

    /// The desk at the reference width: the scene head says where you are, the
    /// hero carries the brand, and the one line the strip used to paint is here
    /// instead.
    #[test]
    fn the_desk_paints_its_head_its_brand_and_its_fleet() {
        let text = paint(100, 30);
        assert!(
            text.contains("home"),
            "the scene bar names the desk: {text}"
        );
        assert!(
            text.contains("~/projects/nuo"),
            "the desk names the project it belongs to: {text}"
        );
        assert!(text.contains("___"), "the brand is painted: {text}");
        assert!(text.contains("1 waiting on you"), "{text}");
    }

    /// The empty strip offers creation and nothing else: no pills, no brand
    /// label standing in for the wordmark the hero already carries
    /// (`[INV-HOME-06]`).
    #[test]
    fn the_desk_strip_is_empty_but_offers_creation() {
        let text = paint(100, 30);
        // The viewport is inset from the terminal edge, so the strip is the
        // first *painted* row rather than row 0 of the surface.
        let strip = text
            .lines()
            .find(|row| row.contains('+'))
            .unwrap_or_else(|| panic!("no creation affordance on the desk: {text}"));
        assert!(
            !strip.contains("nuo"),
            "the strip must not repeat the wordmark: {strip:?}"
        );
        assert!(
            text.lines()
                .take_while(|row| !row.contains("home"))
                .all(|row| !row.contains("nuo")),
            "no brand label on any strip row: {text}"
        );
    }

    /// The desk has no composer: not a prompt, not a hint bar, not a caret. The
    /// composer's absence is the scene capability's answer, so this asserts the
    /// painted surface rather than re-deriving it.
    #[test]
    fn the_desk_paints_no_composer_and_no_hint_bar() {
        let text = paint(100, 30);
        assert!(!text.contains("> "), "the desk has no input prompt: {text}");
        // The model bar / hint line is the footer row; the desk leaves the last
        // usable row to the body instead.
        let last = text.lines().rfind(|l| !l.trim().is_empty());
        assert!(
            last.is_some_and(|row| !row.contains("tokens") && !row.contains("model")),
            "no model bar on the desk: {last:?}"
        );
    }

    /// The scene renders at the project's minimum terminal without panicking or
    /// painting outside its area.
    #[test]
    fn the_desk_paints_at_the_floor_geometry() {
        let width = nuo_ui_primitives::design::MIN_TERMINAL_COLS;
        let height = nuo_ui_primitives::design::MIN_TERMINAL_ROWS;
        let text = paint(width, height);
        assert!(
            !text.contains('\u{00B7}'),
            "no banned separator glyph: {text}"
        );
        assert_eq!(text.lines().count() as u16, height);
    }
}

/// A degraded client or server outranks the project name on the desk's own head
/// band: a desk whose server is draining must never read as a healthy workspace
/// that merely has nothing in it (`[INV-HOME-04]`).
#[cfg(test)]
mod lifecycle_tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use nuo_view::landing::{CarouselKeys, HomeActivity};

    #[test]
    fn a_degraded_client_names_its_state_instead_of_the_project() {
        let keys = CarouselKeys::default();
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
                    carousel_index: 0,
                    carousel_keys: &keys,
                    context: Some("~/projects/nuo"),
                    lifecycle_status: Some("server shutting down…"),
                    tab_bar: Some(nuo_view::view_header::TabBarProps::default()),
                },
                &Theme::default(),
            );
        });
        let buffer = terminal.buffer();
        let (w, h) = buffer.size();
        let mut screen = String::new();
        for y in 0..h {
            for x in 0..w {
                screen.push_str(buffer.get(x, y).unwrap().symbol.as_str());
            }
            screen.push('\n');
        }
        assert!(
            screen.contains("server shutting down"),
            "the degraded state is named: {screen}"
        );
        assert!(
            !screen.contains("~/projects/nuo"),
            "and it replaces the project name rather than sitting beside it: {screen}"
        );
    }
}

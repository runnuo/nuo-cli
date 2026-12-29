//! The shared scene skeleton, proved from painted pixels across every
//! full-screen scene.
//!
//! Every scene — the empty desk, help, command log, diff, dashboard, settings,
//! and the thread stage — starts its head band at the terminal's top edge: row 0
//! is the client TabBar, row 1 is the scene's own SceneBar. The regression this
//! pins is the empty desk once laying itself out from `viewport_rect`, whose
//! top margin pushed the strip down a row and left a blank line above it.

use super::*;
use crate::shell::overlays::command_log::{LogSceneProps, draw_command_log_scene};
use crate::shell::overlays::dashboard::{DashboardFocus, DashboardProps, draw_dashboard};
use crate::shell::overlays::diff_viewer::{DiffSceneProps, draw_diff_scene};
use crate::shell::overlays::help_scene::{HelpSceneProps, draw_help_scene};
use crate::shell::overlays::home_scene::{HomeSceneProps, draw_home_scene};
use crate::shell::render::{
    CarouselKeys, ConfigFocus, FocusPlane, LandingGuidance, ProjectLandingProps, QueueBarProps,
    SettingsProps, StageProps, TabBarItem, TabBarProps, ThreadContext, ViewHints,
    draw_project_landing, draw_settings_view,
};
use nuo_view::landing::HomeActivity;
use nuo_view::model::layout::LayoutMap;
use nuo_view::view_header::SceneKind;

const WIDTH: u16 = 100;
const HEIGHT: u16 = 30;

fn rows(terminal: &graticule::TestTerminal) -> (String, String) {
    let buffer = terminal.buffer();
    let row = |y: u16| -> String {
        (0..WIDTH)
            .map(|x| buffer.get(x, y).unwrap().symbol.as_str().to_string())
            .collect()
    };
    (row(0), row(1))
}

fn tab_bar<'a>(items: &'a [TabBarItem<'a>]) -> TabBarProps<'a> {
    TabBarProps {
        items,
        active_tab: 0,
        ..TabBarProps::default()
    }
}

/// Assert the universal head-band geometry for a non-thread scene.
fn assert_scene_head(
    label: &str,
    scene_label: &str,
    terminal: &graticule::TestTerminal,
    tab_bar_rect: Option<graticule::Rect>,
) {
    assert_eq!(
        tab_bar_rect.map(|r| r.y),
        Some(0),
        "{label}: the TabBar rect must start at the terminal's top edge"
    );
    let (first, second) = rows(terminal);
    assert!(
        first.contains("TABMARK"),
        "{label}: the TabBar owns row 0: {first:?}"
    );
    assert!(
        !second.contains("TABMARK"),
        "{label}: the TabBar must not spill into row 1: {second:?}"
    );
    assert!(
        second.contains(scene_label),
        "{label}: the SceneBar owns row 1 ({scene_label:?}): {second:?}"
    );
    assert!(
        !first.contains(scene_label),
        "{label}: the SceneBar must not spill into row 0: {first:?}"
    );
}

fn home_scene() {
    let theme = Theme::default();
    let keys = CarouselKeys::default();
    let shortcuts = crate::shell::overlays::home_scene::BlankShortcuts::default();
    let items = [TabBarItem::new("TABMARK")];
    let mut terminal = graticule::TestTerminal::new(WIDTH, HEIGHT);
    let mut tab_bar_rect = None;
    terminal.draw(|frame| {
        let rects = draw_home_scene(
            frame,
            HomeSceneProps {
                logo: None,
                guidance: LandingGuidance::Tour,
                activity: HomeActivity::default(),
                carousel_keys: &keys,
                last_mode_summary: "Developer  ~/projects/nuo",
                threads_detail: "Browse or resume saved threads",
                shortcuts: &shortcuts,
                selected: 0,
                hovered: None,
                context: Some("~/projects/nuo"),
                lifecycle_status: None,
                tab_bar: Some(tab_bar(&items)),
            },
            &theme,
        );
        tab_bar_rect = rects.tab_bar_rect;
    });
    assert_scene_head("new tab", "new tab", &terminal, tab_bar_rect);
}

#[test]
fn the_empty_desk_shares_the_terminal_top_edge_skeleton() {
    home_scene();
}

#[test]
fn the_help_scene_shares_the_terminal_top_edge_skeleton() {
    let theme = Theme::default();
    let items = [TabBarItem::new("TABMARK")];
    let mut state = crate::shell::app::state::HelpReferenceState::default();
    let mut terminal = graticule::TestTerminal::new(WIDTH, HEIGHT);
    let mut tab_bar_rect = None;
    terminal.draw(|frame| {
        let rects = draw_help_scene(
            frame,
            HelpSceneProps {
                state: &mut state,
                tab_bar: Some(tab_bar(&items)),
                lifecycle_status: None,
            },
            &theme,
        );
        tab_bar_rect = rects.tab_bar_rect;
    });
    assert_scene_head("help", "help", &terminal, tab_bar_rect);
}

#[test]
fn the_command_log_scene_shares_the_terminal_top_edge_skeleton() {
    let theme = Theme::default();
    let items = [TabBarItem::new("TABMARK")];
    let mut scroll = 0usize;
    let mut layout_map = LayoutMap::default();
    let mut terminal = graticule::TestTerminal::new(WIDTH, HEIGHT);
    let mut tab_bar_rect = None;
    terminal.draw(|frame| {
        let rects = draw_command_log_scene(
            frame,
            LogSceneProps {
                log: None,
                scroll: &mut scroll,
                tab_bar: Some(tab_bar(&items)),
                lifecycle_status: None,
            },
            &mut layout_map,
            &theme,
        );
        tab_bar_rect = rects.tab_bar_rect;
    });
    assert_scene_head("log", "log", &terminal, tab_bar_rect);
}

#[test]
fn the_diff_scene_shares_the_terminal_top_edge_skeleton() {
    let theme = Theme::default();
    let items = [TabBarItem::new("TABMARK")];
    let mut terminal = graticule::TestTerminal::new(WIDTH, HEIGHT);
    let mut tab_bar_rect = None;
    terminal.draw(|frame| {
        let rects = draw_diff_scene(
            frame,
            DiffSceneProps {
                state: None,
                tab_bar: Some(tab_bar(&items)),
                lifecycle_status: None,
            },
            &theme,
        );
        tab_bar_rect = rects.tab_bar_rect;
    });
    assert_scene_head("diff", "diff", &terminal, tab_bar_rect);
}

#[test]
fn the_dashboard_shares_the_terminal_top_edge_skeleton() {
    let theme = Theme::default();
    let items = [TabBarItem::new("TABMARK")];
    let time_format = crate::shell::render::test_time_format();
    let mut list_scroll = 0usize;
    let mut detail_scroll = 0usize;
    let mut terminal = graticule::TestTerminal::new(WIDTH, HEIGHT);
    let mut tab_bar_rect = None;
    terminal.draw(|frame| {
        let rects = draw_dashboard(
            frame,
            DashboardProps {
                time_format,
                now_secs: 200,
                rows: &[],
                selected: 0,
                focus: DashboardFocus::Detail,
                list_scroll: &mut list_scroll,
                list_follow: true,
                detail_scroll: &mut detail_scroll,
                log: &[],
                prompting: false,
                prompt_create_new: false,
                prompt_text: "",
                cursor_position: 0,
                current_session_id: "",
                show_caret: false,
                tab_bar: Some(tab_bar(&items)),
                filter: "",
                filtering: false,
                view_usage: false,
                usage_report: None,
                usage_loading: false,
                usage_scroll: 0,
                lifecycle_status: None,
            },
            &theme,
        );
        tab_bar_rect = rects.tab_bar_rect;
    });
    assert_scene_head("dashboard", "dashboard", &terminal, tab_bar_rect);
}

#[test]
fn the_settings_view_shares_the_terminal_top_edge_skeleton() {
    let theme = Theme::default();
    let custom = nuo_ui_primitives::ColorSchemeConfig::default();
    let tui_config = nuo_view::tui_config::TuiConfig::default();
    let items = [TabBarItem::new("TABMARK")];
    let mut category_scroll = 0usize;
    let mut detail_scroll = 0usize;
    let mut terminal = graticule::TestTerminal::new(WIDTH, HEIGHT);
    let mut tab_bar_rect = None;
    terminal.draw(|frame| {
        let rects = draw_settings_view(
            frame,
            SettingsProps {
                category_index: 0,
                detail_index: 0,
                hover_index: None,
                focus: ConfigFocus::Categories,
                color_scheme: "zen",
                custom_color_scheme: &custom,
                cli_plugins: &[],
                plugin_configs: &[],
                workspace: "",
                theme_files: &[],
                category_scroll: &mut category_scroll,
                detail_scroll: &mut detail_scroll,
                breadcrumbs: Some("Main › Settings"),
                theme: &theme,
                profile: &graticule::TerminalProfile::direct_color(),
                tui_config: &tui_config,
                tab_bar: Some(tab_bar(&items)),
                lifecycle_status: None,
            },
        );
        tab_bar_rect = rects.tab_bar_rect;
    });
    assert_scene_head("settings", "settings", &terminal, tab_bar_rect);
}

#[test]
fn the_thread_stage_shares_the_terminal_top_edge_skeleton() {
    let theme = Theme::default();
    let keys = CarouselKeys::default();
    let items = [TabBarItem::new("TABMARK")];
    let mut terminal = graticule::TestTerminal::new(WIDTH, HEIGHT);
    let mut tab_bar_rect = None;
    terminal.draw(|frame| {
        let render = draw_project_landing(
            frame,
            ProjectLandingProps {
                stage: StageProps {
                    history_preview: false,
                    activity: "",
                    backoff: None,
                    awaiting_permission: false,
                    spinner_phase: 0,
                    input: "",
                    chrome_hidden: false,
                    queue_bar: QueueBarProps {
                        items: &[],
                        blocked: false,
                        expand_key: None,
                    },
                    tasks_bar: Default::default(),
                    interrupt_key: None,
                    page_hints: Some(ViewHints {
                        kind: SceneKind::Thread,
                        agent: None,
                        context: Some("THREADTITLE"),
                        context_warn: false,
                        breadcrumbs: None,
                        can_back: false,
                        can_forward: false,
                    }),
                    tab_bar: Some(tab_bar(&items)),
                    thread_context: Some(ThreadContext {
                        agent: Some("Developer"),
                        workspace: "~/projects/nuo",
                        unattended: false,
                        confined: true,
                    }),
                    round_started_at: None,
                    focus_plane: FocusPlane::Composer,
                    theme: &theme,
                    time_format: crate::shell::render::test_time_format(),
                },
                logo: None,
                guidance: LandingGuidance::Tour,
                carousel_index: 0,
                carousel_keys: &keys,
            },
        );
        tab_bar_rect = render.tab_bar_rect;
    });
    assert_eq!(
        tab_bar_rect.map(|r| r.y),
        Some(0),
        "thread: the TabBar rect must start at the terminal's top edge"
    );
    let (first, second) = rows(&terminal);
    assert!(
        first.contains("TABMARK"),
        "thread: the TabBar owns row 0: {first:?}"
    );
    assert!(
        second.contains("THREADTITLE"),
        "thread: the SceneBar owns row 1: {second:?}"
    );
    assert!(
        !first.contains("THREADTITLE"),
        "thread: the SceneBar must not spill into row 0: {first:?}"
    );
}

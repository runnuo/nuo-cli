//! One scene per settings category.
//!
//! The settings view is a full-screen peer with five categories, and its
//! Appearance detail pane carries the `ColorPaletteSpecimen` that must paint on
//! the *candidate* theme's own surface (`[INV-TUI-PREVIEW-01]`). Snapshotting
//! only the Appearance category would leave four panes — including the two web
//! axes, the only place credentials and provider readiness are described —
//! unverified, which is why each category gets a frame.

use graticule::{Frame, TerminalProfile};
use nuo_ui_primitives::color_scheme::ColorSchemeConfig;
use nuo_ui_primitives::theme::Theme;
use nuo_view::tui_config::TuiConfig;
use nuo_view::view_header::TabBarProps;
use nuo_view::views::settings::{ConfigFocus, SettingsProps, draw_settings_view};

use super::super::SceneCtx;
use super::super::fixtures::{StageFixture, plugin_config};

/// `/settings` → Appearance: the scheme list beside the live specimen, with the
/// active scheme's row selected.
pub fn appearance(frame: &mut Frame<'_>, ctx: &SceneCtx<'_>) {
    let detail_index = Theme::color_scheme_index(ctx.theme_id);
    paint(frame, ctx, 0, detail_index, None);
}

/// `/settings` → Components: per-component defaults and the expanded-step map.
pub fn components(frame: &mut Frame<'_>, ctx: &SceneCtx<'_>) {
    paint(frame, ctx, 1, 0, None);
}

/// `/settings` → a plugin configuration page: the declared fields of the
/// first group the plugin declares.
pub fn plugin_search(frame: &mut Frame<'_>, ctx: &SceneCtx<'_>) {
    let config = plugin_config();
    let pages = nuo_view::views::settings_categories(std::slice::from_ref(&config));
    let index = nuo_view::views::settings::resolve_category("web/search", &pages).unwrap_or(0);
    paint(frame, ctx, index, 0, Some(&config));
}

/// `/settings` → the plugin's second configuration page.
pub fn plugin_reader(frame: &mut Frame<'_>, ctx: &SceneCtx<'_>) {
    let config = plugin_config();
    let pages = nuo_view::views::settings_categories(std::slice::from_ref(&config));
    let index = nuo_view::views::settings::resolve_category("web/reader", &pages).unwrap_or(0);
    paint(frame, ctx, index, 0, Some(&config));
}

/// `/settings` → System: the workspace path and the terminal-level toggles.
pub fn system(frame: &mut Frame<'_>, ctx: &SceneCtx<'_>) {
    let config = plugin_config();
    let pages = nuo_view::views::settings_categories(std::slice::from_ref(&config));
    let index = nuo_view::views::settings::resolve_category("system", &pages).unwrap_or(0);
    paint(frame, ctx, index, 0, Some(&config));
}

/// Paint the full settings view for one category.
///
/// The terminal profile is derived from the palette exactly as the shell derives
/// it: a monochrome scheme gets the monochrome profile, so the specimen renders
/// the degradation the user would actually see.
fn paint(
    frame: &mut Frame<'_>,
    ctx: &SceneCtx<'_>,
    category_index: usize,
    detail_index: usize,
    plugin: Option<&nuo_protocol::PluginConfigView>,
) {
    let fixture = StageFixture::running();
    let profile = if ctx.theme.is_monochrome() {
        TerminalProfile::dec_vt100_monochrome()
    } else {
        TerminalProfile::direct_color()
    };
    let tui_config = TuiConfig::default();
    let custom = ColorSchemeConfig::default();
    let mut category_scroll = 0usize;
    let mut detail_scroll = 0usize;
    let tab_bar: TabBarProps<'_> = TabBarProps {
        active_tab: 2,
        ..fixture.tab_bar(ctx.spinner_phase)
    };
    draw_settings_view(
        frame,
        SettingsProps {
            category_index,
            detail_index,
            hover_index: None,
            focus: ConfigFocus::Detail,
            color_scheme: ctx.theme_id,
            custom_color_scheme: &custom,
            cli_plugins: &[],
            plugin_configs: plugin.map(std::slice::from_ref).unwrap_or(&[]),
            workspace: "/data/projects/nuo",
            theme_files: &[],
            category_scroll: &mut category_scroll,
            detail_scroll: &mut detail_scroll,
            breadcrumbs: None,
            theme: ctx.theme,
            profile: &profile,
            tui_config: &tui_config,
            tab_bar: Some(tab_bar),
            lifecycle_status: None,
        },
    );
}

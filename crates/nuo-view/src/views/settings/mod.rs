//! Modular Settings View (`/settings`): first-class, full-screen configuration center.
//!
//! Layout: the shared two-row head band (row 1 the session identity, row 2 the
//! scene row naming `settings` with the category breadcrumb), then a
//! two-pane body — a left category nav (`panel` tone) and the right detail pane
//! (a sunken body tone). There is no footer band: the exits live on the scene
//! row. There is also no per-pane prose header naming the selected category —
//! the highlighted nav item already says which pane is active, so the right pane
//! is pure content.
//!
//! The left nav is **dynamic**: two client-owned pages (appearance, components),
//! one page per configuration group every installed plugin declares, and the
//! system page. A plugin's pages come from the schema snapshot the server sent
//! ([`nuo_protocol::PluginConfigView`]); the client never hardcodes a plugin, a
//! field or a vendor.
//!
//! Subdivided into dedicated per-category modules:
//! - [`appearance`]: Themes and palette swatches
//! - [`components`]: Interactive component styles, default disclosure states, and auto-scroll
//! - [`plugin`]: one generic page per plugin-declared configuration group
//! - [`system`]: Paths, runtime info, version
pub mod appearance;
pub mod components;
pub mod plugin;
pub mod system;

use graticule_canvas::{
    Block as RtBlock, Color, Constraint, Direction, Frame, Layout, Line, Modifier, Paragraph, Rect,
    Span, Style, Wrap,
};
use nuo_protocol::PluginConfigView;
use nuo_ui_primitives::ColorSchemeConfig;

use crate::scene_frame::{SceneHead, draw_scene_frame};
use crate::view_header::{TabBarNavRects, TabBarProps, ViewHints, ViewKind};
use nuo_ui_primitives::Theme;
use nuo_ui_primitives::primitives::{
    ElevationContainer, SCROLL_EDGE_MARGIN, draw_scrollbar, resolve_scroll,
};
/// Width of the left navigation pane (its outer rect, before inner padding).
const NAV_WIDTH: u16 = 22;

/// Inner padding applied to each pane: 1 row top/bottom and 2 columns
/// left/right. Symmetric, so the two panes' content aligns, neither hugs the
/// pane border, and the wider column inset gives the identity columns room to
/// breathe against the pane edge.
const BODY_PAD_ROWS: u16 = 1;
const BODY_PAD_COLS: u16 = 2;

/// Shrink a rect by the shared pane padding (`rows` vertically, `cols`
/// horizontally, saturating).
fn inset_body(rect: Rect) -> Rect {
    Rect {
        x: rect.x.saturating_add(BODY_PAD_COLS),
        y: rect.y.saturating_add(BODY_PAD_ROWS),
        width: rect.width.saturating_sub(BODY_PAD_COLS.saturating_mul(2)),
        height: rect.height.saturating_sub(BODY_PAD_ROWS.saturating_mul(2)),
    }
}

/// Which pane of the Settings View currently owns keyboard focus.
#[derive(PartialEq, Eq, Clone, Copy, Debug, Default)]
pub enum ConfigFocus {
    /// Left pane: settings category navigation.
    #[default]
    Categories,
    /// Right pane: Detail configuration options and controls.
    Detail,
}

/// What one Settings page is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsCategoryId {
    Appearance,
    Components,
    /// One configuration group declared by an installed plugin.
    Plugin {
        plugin: String,
        group: String,
    },
    System,
}

/// One entry in the Settings left nav: the page identity plus the labels a
/// client shows and a `nuo settings <name>` argument matches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsCategory {
    pub id: SettingsCategoryId,
    pub title: String,
    /// Stable, addressable name: `appearance`, `components`, `system`, or
    /// `<plugin>/<group>` for a plugin page.
    pub slug: String,
}

impl SettingsCategory {
    pub fn is_appearance(&self) -> bool {
        self.id == SettingsCategoryId::Appearance
    }

    pub fn is_components(&self) -> bool {
        self.id == SettingsCategoryId::Components
    }

    /// The `(plugin, group)` this page configures, for a plugin page.
    pub fn plugin_page(&self) -> Option<(&str, &str)> {
        match &self.id {
            SettingsCategoryId::Plugin { plugin, group } => Some((plugin, group)),
            _ => None,
        }
    }
}

/// The Settings left-nav pages, in order.
///
/// Client-owned pages come first (appearance, components), then one page per
/// configuration group every installed plugin declares (plugins sorted by id,
/// groups in schema order), then the system page. A server with no configurable
/// plugin therefore shows exactly the three built-in pages.
pub fn settings_categories(plugins: &[PluginConfigView]) -> Vec<SettingsCategory> {
    let mut pages = vec![
        SettingsCategory {
            id: SettingsCategoryId::Appearance,
            title: "Appearance".to_string(),
            slug: "appearance".to_string(),
        },
        SettingsCategory {
            id: SettingsCategoryId::Components,
            title: "Components".to_string(),
            slug: "components".to_string(),
        },
    ];
    let mut plugin_ids: Vec<&PluginConfigView> = plugins.iter().collect();
    plugin_ids.sort_by(|a, b| a.plugin_id.cmp(&b.plugin_id));
    for view in plugin_ids {
        for group in &view.schema.groups {
            pages.push(SettingsCategory {
                id: SettingsCategoryId::Plugin {
                    plugin: view.plugin_id.clone(),
                    group: group.id.clone(),
                },
                title: group.title.clone(),
                slug: format!("{}/{}", view.plugin_id, group.id),
            });
        }
    }
    pages.push(SettingsCategory {
        id: SettingsCategoryId::System,
        title: "System & Info".to_string(),
        slug: "system".to_string(),
    });
    pages
}

/// Resolve a `nuo settings <name>` argument (or `NUO_SETTINGS_NAV`) against the
/// current page list.
///
/// An all-digit argument is a positional index. Otherwise the name is matched,
/// in order, against a page's slug, a built-in alias, a plugin group id, a
/// group title (case-insensitive), or a plugin id (its first page).
pub fn resolve_category(name: &str, categories: &[SettingsCategory]) -> Option<usize> {
    let name = name.trim().to_ascii_lowercase();
    if name.is_empty() {
        return None;
    }
    if let Ok(index) = name.parse::<usize>() {
        return (index < categories.len()).then_some(index);
    }
    let by_slug = categories
        .iter()
        .position(|category| category.slug.eq_ignore_ascii_case(&name));
    if by_slug.is_some() {
        return by_slug;
    }
    let builtin = match name.as_str() {
        "appearance" | "theme" | "themes" | "look" => Some(SettingsCategoryId::Appearance),
        "components" | "component" | "interactive" | "disclosure" | "widgets" => {
            Some(SettingsCategoryId::Components)
        }
        "system" | "info" | "about" | "paths" | "runtime" => Some(SettingsCategoryId::System),
        _ => None,
    };
    if let Some(id) = builtin {
        return categories.iter().position(|category| category.id == id);
    }
    let by_group = categories.iter().position(|category| match &category.id {
        SettingsCategoryId::Plugin { group, .. } => group.eq_ignore_ascii_case(&name),
        _ => false,
    });
    if by_group.is_some() {
        return by_group;
    }
    let by_title = categories
        .iter()
        .position(|category| category.title.eq_ignore_ascii_case(&name));
    if by_title.is_some() {
        return by_title;
    }
    // A plugin id names its first page.
    categories.iter().position(|category| {
        matches!(
            &category.id,
            SettingsCategoryId::Plugin { plugin, .. } if plugin.eq_ignore_ascii_case(&name)
        )
    })
}

/// The number of selectable rows in one page's detail pane.
///
/// Used by the shell to wrap ↑/↓ without re-deriving what the renderer draws:
/// the appearance and system pages report their own counts, and a plugin page
/// counts the fields that currently apply.
pub fn detail_item_count(
    category: &SettingsCategory,
    theme_files: &[nuo_ui_primitives::ThemeFile],
    plugins: &[PluginConfigView],
    profile: &graticule_canvas::TerminalProfile,
) -> usize {
    match &category.id {
        SettingsCategoryId::Appearance => appearance::item_count(theme_files, profile),
        SettingsCategoryId::Components => components::item_count(),
        SettingsCategoryId::System => system::item_count(),
        SettingsCategoryId::Plugin { plugin, group } => plugins
            .iter()
            .find(|view| &view.plugin_id == plugin)
            .map_or(0, |view| plugin::visible_fields(view, group).len()),
    }
}

/// Geometry sub-rects returned by [`draw_settings_view`].
#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct ConfigRects {
    pub area: Rect,
    pub category_body: Rect,
    pub detail_body: Rect,
    pub selected_row_rect: Option<Rect>,
    /// Bounding rects for each rendered category item in the left nav: `(category_index, rect)`.
    pub category_rects: Vec<(usize, Rect)>,
    /// Every visible detail row as `(detail_index, rect)`, mounted as pointer
    /// targets so the row under the mouse can light up.
    pub row_rects: Vec<(usize, Rect)>,
    /// Full bounding rect for the top tab bar row (a paint rect, not a hit target).
    pub tab_bar_rect: Option<Rect>,
    /// Every pointer target the Tier-1 strip placed, unflattened.
    ///
    /// A scene that paints the strip forwards this verbatim rather than
    /// re-projecting the same ten fields: six copies of that projection had
    /// to be kept in step by hand.
    pub tab_bar: TabBarNavRects,
}

/// Properties passed to render the complete Settings View.
pub struct SettingsProps<'a> {
    pub category_index: usize,
    pub detail_index: usize,
    /// Detail row currently under the mouse pointer, if any. Drives the row's
    /// hover band so the pointer and the keyboard cursor share one affordance;
    /// `None` when the pointer is elsewhere.
    pub hover_index: Option<usize>,
    pub focus: ConfigFocus,
    pub color_scheme: &'a str,
    pub custom_color_scheme: &'a ColorSchemeConfig,
    /// Active local extensions, independent of the server snapshot.
    pub cli_plugins: &'a [String],
    /// Effective configuration of every plugin the server reports, which is
    /// also what the dynamic left-nav pages are derived from.
    pub plugin_configs: &'a [PluginConfigView],
    pub workspace: &'a str,
    /// Pre-loaded workspace/user theme files (injected by the shell so `nuo-view`
    /// never touches the filesystem during rendering, `[INV-ARCH-VIEW-ZERO-IO]`).
    pub theme_files: &'a [nuo_ui_primitives::ThemeFile],
    pub category_scroll: &'a mut usize,
    pub detail_scroll: &'a mut usize,
    pub breadcrumbs: Option<&'a str>,
    pub theme: &'a Theme,
    pub profile: &'a graticule_canvas::TerminalProfile,
    pub tui_config: &'a crate::tui_config::TuiConfig,
    /// Client-global TabBar projection.
    /// Tier 1 of the head band, carrying open tabs and active tab selection.
    pub tab_bar: Option<TabBarProps<'a>>,
    /// Client/server lifecycle warning (reconnecting, draining, failed, link lost),
    /// surfaced in Tier 2 `SceneBar` so server degradation stays visible in Settings.
    pub lifecycle_status: Option<&'a str>,
}

/// Draw the full-screen Settings View.
pub fn draw_settings_view(frame: &mut Frame, mut props: SettingsProps<'_>) -> ConfigRects {
    let categories = settings_categories(props.plugin_configs);
    let selected_index = props.category_index.min(categories.len().saturating_sub(1));

    let (scene_context, scene_warn) = match props.lifecycle_status {
        Some(status) => (Some(status), true),
        None => (props.breadcrumbs.map(str::trim), false),
    };
    let head = SceneHead {
        tab_bar: props.tab_bar,
        hints: Some(ViewHints {
            kind: ViewKind::Settings,
            agent: None,
            context: scene_context,
            context_warn: scene_warn,
            breadcrumbs: None,
            can_back: false,
            can_forward: false,
        }),
        thread_context: None,
    };
    // Settings has no footer band: its exits live on the scene row.
    let skeleton = draw_scene_frame(frame, head, 0, props.theme);
    let area = skeleton.area;
    let body_rect = skeleton.body;

    // The two panes each carry a 1-row / 2-column inner padding,
    // and the two panes are colour-differentiated from each other: the left nav
    // sits on `panel()`, the right detail body on the deeper `pane_sunken()`
    // rung — neither collapses onto the `raised()` head band above them.
    let inner_body = body_rect;

    let body_chunks = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Length(NAV_WIDTH), Constraint::Min(20)])
        .split(inner_body);

    let category_rect = body_chunks[0];
    let detail_rect = body_chunks[1];

    // Left pane contrasting surface (panel tone, distinct from view surface)
    let category_pane = ElevationContainer::panel().render(frame, category_rect, props.theme);

    // Right pane main canvas body (sunken tone, distinct from the head band
    // above and the left nav beside it).
    let detail_pane = Rect {
        x: detail_rect.x,
        y: detail_rect.y,
        width: detail_rect.width,
        height: detail_rect.height,
    };
    frame.render_widget(
        &mut RtBlock::default().style(Style::default().bg(props.theme.pane_sunken())),
        detail_pane,
    );

    // Left pane nav body, inset by the shared pane padding.
    let category_inner = inset_body(category_pane);
    let category_rects = draw_categories_pane(
        frame,
        category_inner,
        &mut props,
        &categories,
        selected_index,
    );

    // Right pane: the detail body fills the pane beneath the shared padding.
    // There is deliberately **no per-pane header band**: the selected category
    // is already named by the highlighted left-nav item, so a prose header
    // restating it ("Theme selection and color palette customization.") only
    // repeated the navigation and spent a strip of chrome saying nothing. The
    // body's own `pane_sunken` tone already separates this pane from the left
    // nav (`panel`) and from the head band above (`raised`).
    let detail_content = inset_body(detail_pane);

    // The detail body carries the sunken tone, so its rows rest on it.
    frame.render_widget(
        &mut RtBlock::default().style(Style::default().bg(props.theme.pane_sunken())),
        detail_content,
    );

    let detail_inner_rect = detail_content;

    let focused = props.focus == ConfigFocus::Detail;
    let detail = match categories.get(selected_index).map(|category| &category.id) {
        Some(SettingsCategoryId::Appearance) => {
            appearance::draw_appearance_detail(frame, detail_inner_rect, &mut props, focused)
        }
        Some(SettingsCategoryId::Components) => {
            components::draw_components_detail(frame, detail_inner_rect, &mut props, focused)
        }
        Some(SettingsCategoryId::Plugin { plugin, group }) => {
            plugin::draw_plugin_detail(frame, detail_inner_rect, &mut props, focused, plugin, group)
        }
        _ => system::draw_system_detail(frame, detail_inner_rect, &mut props, focused),
    };

    // No footer band: the Settings center has no bottom key strip. Its own
    // affordances (and its exit) already live on the head band's namespace row.

    ConfigRects {
        area,
        category_body: category_rect,
        detail_body: detail_rect,
        selected_row_rect: detail.selected_row,
        category_rects,
        row_rects: detail.rows,
        tab_bar: skeleton.tab_bar_nav,
        tab_bar_rect: skeleton.tab_bar,
    }
}

fn draw_categories_pane(
    frame: &mut Frame,
    area: Rect,
    props: &mut SettingsProps<'_>,
    categories: &[SettingsCategory],
    selected_index: usize,
) -> Vec<(usize, Rect)> {
    let mut lines: Vec<Line<'static>> = Vec::new();
    let is_focused = props.focus == ConfigFocus::Categories;

    let selected_line = Some(selected_index * 2);
    let nav_width = area.width as usize;

    for (i, cat) in categories.iter().enumerate() {
        let is_selected = i == selected_index;
        let banded = is_selected && is_focused;
        let band = if banded {
            props.theme.row_hover_band(&[])
        } else {
            Color::Reset
        };

        let mut style = if banded {
            Style::default()
                .bg(band)
                .fg(props.theme.band_text(band, props.theme.brand()))
                .add_modifier(Modifier::BOLD)
        } else if is_selected {
            Style::default()
                .fg(props.theme.fg())
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(props.theme.muted())
        };
        if banded && props.theme.elevation.is_structured() {
            style = style.add_modifier(Modifier::REVERSE);
        }

        let title = cat.title.as_str();
        let mut spans = vec![Span::styled(title.to_string(), style)];
        let used = unicode_width::UnicodeWidthStr::width(title);
        if banded && nav_width > used {
            spans.push(Span::styled(
                " ".repeat(nav_width - used),
                Style::default().bg(band),
            ));
        }
        let mut line = Line::from(spans);
        if banded {
            line = line.style(Style::default().bg(band));
        }
        lines.push(line);
        lines.push(Line::from(""));
    }

    // The pane's 1-row / 2-column padding is applied by the caller, so the nav
    // body fills this rect as-is.
    let inner_area = area;

    let visible_rows = inner_area.height as usize;
    let content_len = lines.len();

    let (content_offset, max_scroll) = resolve_scroll(
        props.category_scroll,
        visible_rows,
        content_len,
        selected_line,
        SCROLL_EDGE_MARGIN,
    );

    let mut p = Paragraph::new(lines)
        .scroll(content_offset as u16, 0)
        .style(Style::default().bg(props.theme.panel()));
    frame.render_widget(&mut p, inner_area);

    if max_scroll > 0 && area.width > 5 {
        // Keep the track inside the nav pane's own right edge (its last column,
        // always blank) instead of the adjacent detail pane.
        let track_host = Rect {
            x: area.x,
            y: area.y,
            width: area.width.saturating_sub(2),
            height: area.height,
        };
        draw_scrollbar(frame, track_host, content_offset, max_scroll, props.theme);
    }

    let mut category_rects = Vec::new();
    for (i, _) in categories.iter().enumerate() {
        let line_top = i * 2;
        if line_top < content_offset || line_top >= content_offset + visible_rows {
            continue;
        }
        let rel_y = line_top.saturating_sub(content_offset) as u16;
        let screen_y = inner_area.y + rel_y;
        let avail_h = inner_area.height.saturating_sub(rel_y).min(2);
        if avail_h > 0 {
            category_rects.push((
                i,
                Rect {
                    x: inner_area.x,
                    y: screen_y,
                    width: inner_area.width,
                    height: avail_h,
                },
            ));
        }
    }
    category_rects
}

/// Screen rects reported by a scrollable detail pane.
pub(super) struct ScrollableRects {
    /// The keyboard cursor's row (used to anchor dropdown popovers).
    pub selected_row: Option<Rect>,
    /// Every *visible* selectable row, as `(detail_index, rect)`. Mounted as
    /// pointer hit targets so a row can light up under the mouse.
    pub rows: Vec<(usize, Rect)>,
}

/// Render a scrollable detail pane and report where its selectable rows landed.
///
/// `selectable` maps each selectable row's `detail_index` to the content line
/// where that row begins, in ascending line order. Each row's reported rect
/// spans every line up to the next row's start — the row's own label line, any
/// wrapped description lines, and the blank separator beneath it — so the whole
/// block responds to the pointer with no dead gaps. Rows scrolled out of the
/// viewport are omitted.
///
/// Rows that carry no highlight rest on the pane's own sunken body tone
/// (`theme.pane_sunken()`), so a detail pane reads as a recessed region distinct
/// from the `raised` head band above it.
pub(super) fn render_scrollable_indexed(
    frame: &mut Frame,
    rect: Rect,
    lines: Vec<Line<'static>>,
    scroll: &mut usize,
    selected_line: Option<usize>,
    selectable: &[(usize, usize)],
    theme: &Theme,
) -> ScrollableRects {
    let visible = rect.height as usize;
    let content_len = lines.len();
    let body_bg = theme.pane_sunken();

    let (content_offset, max_scroll) = resolve_scroll(
        scroll,
        visible,
        content_len,
        selected_line,
        SCROLL_EDGE_MARGIN,
    );

    // The detail pane owns the full pane width (no outer margin), so the
    // scrollbar has nowhere to live *outside* the content. Draw it in the
    // pane's own last column instead: every detail row pads itself to the full
    // width, so that column is always the row's own blank space and the track
    // never covers text. (Passing a body two columns narrower makes
    // `draw_scrollbar`'s `body.width + SCROLLBAR_GAP` land on the last column.)
    let mut p = Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .scroll(content_offset as u16, 0)
        .style(Style::default().bg(body_bg));
    frame.render_widget(&mut p, rect);

    if max_scroll > 0 && rect.width > 4 {
        let track_host = Rect {
            x: rect.x,
            y: rect.y,
            width: rect.width.saturating_sub(2),
            height: rect.height,
        };
        draw_scrollbar(frame, track_host, content_offset, max_scroll, theme);
    }

    let rect_for_line = |line: usize| -> Option<Rect> {
        if line >= content_offset && line < content_offset + visible {
            let row_y = rect.y + (line - content_offset) as u16;
            Some(Rect::new(rect.x, row_y, rect.width, 1))
        } else {
            None
        }
    };

    let selected_row = selected_line.and_then(rect_for_line);
    let rows = selectable
        .iter()
        .enumerate()
        .filter_map(|(i, &(index, line))| {
            // Block extent: this row's start through the next row's start (the
            // last row runs to the end of the content).
            let end = selectable
                .get(i + 1)
                .map(|&(_, next)| next)
                .unwrap_or(content_len)
                .max(line + 1);
            let start_y = line.saturating_sub(content_offset).min(visible);
            let end_y = end.saturating_sub(content_offset).min(visible);
            if start_y >= visible || end_y <= start_y {
                return None;
            }
            let top = rect.y + start_y as u16;
            let height = (end_y - start_y) as u16;
            Some((index, Rect::new(rect.x, top, rect.width, height)))
        })
        .collect();

    ScrollableRects { selected_row, rows }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nuo_protocol::{
        PluginConfigField, PluginConfigFieldKind, PluginConfigGroup, PluginConfigSchema,
    };
    use serde_json::json;
    use std::collections::BTreeMap;

    fn plugin_view(plugin: &str, groups: &[(&str, &str)]) -> PluginConfigView {
        let schema = PluginConfigSchema {
            groups: groups
                .iter()
                .map(|(id, title)| PluginConfigGroup {
                    id: (*id).into(),
                    title: (*title).into(),
                    description: String::new(),
                })
                .collect(),
            fields: vec![PluginConfigField {
                id: format!("{}.enabled", groups[0].0),
                group: groups[0].0.into(),
                label: "Enabled".into(),
                description: String::new(),
                kind: PluginConfigFieldKind::Bool,
                default: Some(json!(true)),
                options: Vec::new(),
                min: None,
                max: None,
                step: None,
                unit: None,
                env: None,
                when: None,
                required: false,
            }],
        };
        let values = schema.defaults();
        let secrets = BTreeMap::new();
        PluginConfigView {
            plugin_id: plugin.into(),
            revision: 0,
            schema,
            values,
            secrets,
        }
    }

    #[test]
    fn pages_are_built_ins_plus_one_per_plugin_group() {
        let plugins = vec![
            plugin_view("zeta", &[("main", "Zeta")]),
            plugin_view("alpha", &[("one", "Alpha One"), ("two", "Alpha Two")]),
        ];
        let pages = settings_categories(&plugins);
        let slugs: Vec<&str> = pages.iter().map(|page| page.slug.as_str()).collect();
        assert_eq!(
            slugs,
            [
                "appearance",
                "components",
                "alpha/one",
                "alpha/two",
                "zeta/main",
                "system"
            ],
            "plugins are sorted by id and groups keep schema order"
        );
        assert_eq!(pages[2].title, "Alpha One");
        assert!(pages[2].plugin_page() == Some(("alpha", "one")));
    }

    #[test]
    fn a_server_without_configurable_plugins_shows_only_built_in_pages() {
        let pages = settings_categories(&[]);
        let slugs: Vec<&str> = pages.iter().map(|page| page.slug.as_str()).collect();
        assert_eq!(slugs, ["appearance", "components", "system"]);
    }

    #[test]
    fn names_resolve_by_slug_alias_group_title_or_plugin() {
        let plugins = vec![plugin_view("alpha", &[("one", "Alpha One")])];
        let pages = settings_categories(&plugins);
        assert_eq!(resolve_category("appearance", &pages), Some(0));
        assert_eq!(resolve_category("THEME", &pages), Some(0));
        assert_eq!(resolve_category("0", &pages), Some(0));
        assert_eq!(resolve_category("components", &pages), Some(1));
        assert_eq!(resolve_category("alpha/one", &pages), Some(2));
        assert_eq!(resolve_category("one", &pages), Some(2));
        assert_eq!(resolve_category("alpha one", &pages), Some(2));
        assert_eq!(resolve_category("alpha", &pages), Some(2));
        assert_eq!(resolve_category("system", &pages), Some(3));
        assert_eq!(resolve_category("info", &pages), Some(3));
        assert_eq!(resolve_category("3", &pages), Some(3));
        assert_eq!(resolve_category("9", &pages), None);
        assert_eq!(resolve_category("invalid", &pages), None);
    }

    #[test]
    fn detail_item_count_tracks_the_visible_fields() {
        let direct = graticule_canvas::TerminalProfile::direct_color();
        let plugins = vec![plugin_view("alpha", &[("one", "Alpha One")])];
        let pages = settings_categories(&plugins);
        assert!(detail_item_count(&pages[0], &[], &plugins, &direct) >= 5);
        // The Components pane is derived from the declared tool registry plus
        // the reasoning / density / auto-scroll behaviour rows, so
        // it must track `item_count()` rather than a frozen literal.
        assert_eq!(
            detail_item_count(&pages[1], &[], &plugins, &direct),
            components::item_count()
        );
        assert_eq!(
            components::item_count(),
            crate::disclosure_config::COMPONENTS.len() + 2,
            "one row per *disclosable* component, plus reasoning and auto-scroll"
        );
        assert_eq!(
            detail_item_count(&pages[2], &[], &plugins, &direct),
            1,
            "a plugin page counts the fields that currently apply"
        );
        assert_eq!(detail_item_count(&pages[3], &[], &plugins, &direct), 5);

        let mono = graticule_canvas::TerminalProfile::dec_vt100_monochrome();
        assert_eq!(detail_item_count(&pages[0], &[], &plugins, &mono), 1);
    }
}

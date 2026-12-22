//! The declarative visual elevation and structural framing system.
//!
//! # Architecture
//!
//! Rather than hardcoding raw background colors or ad-hoc border checks scattered across
//! view components, visual hierarchy is modeled through formal [`ElevationLevel`]s and
//! rendered via [`ElevationContainer`].
//!
//! Depending on the active [`crate::elevation::ElevationArchetype`]:
//! - **Chromatic (TrueColor):** Surfaces are distinguished by subtle background luminance deltas
//!   (`app_bg` -> `surface` -> `code_bg` -> `panel_bg`). Zero border/margin overhead.
//! - **Structured (Monochrome / Linux VT / getty):** Background fills are forbidden or clamped.
//!   Boundaries are rendered as explicit ASCII/CP437 boxes (`+--+`, `|`), and active focus
//!   strictly uses DEC VT100 standard **reverse video (`Modifier::REVERSE` / SGR 7)**.
//! - **Hybrid (Ansi16):** Employs standard 16-color high-contrast foregrounds and clean dividers.

use graticule_canvas::{
    Block as RtBlock, Clear, Color, Constraint, Direction, Frame, Layout, Line, Margin, Modifier,
    Paragraph, Rect, Span, Style,
};

use crate::design::{MODAL_INNER_H_PADDING, MODAL_INNER_V_PADDING};
use crate::theme::Theme;

/// Visual elevation archetype governing container framing and spatial insets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ElevationArchetype {
    /// ITU-T T.416 DirectColor TrueColor environments.
    /// Visual hierarchy is expressed via chromatic luminance gradients.
    #[default]
    Chromatic,
    /// ECMA-48 Ansi16 environments.
    Hybrid,
    /// Monochrome, Linux VT (/dev/tty1..6), and serial emergency consoles.
    Structured,
}

impl ElevationArchetype {
    /// Spatial cost deducted before evaluating responsive breakpoints and child viewports.
    pub const fn inner_bounds(self, rect: Rect) -> Rect {
        match self {
            Self::Chromatic | Self::Hybrid => rect,
            Self::Structured => Rect::new(
                rect.x + 1,
                rect.y + 1,
                rect.width.saturating_sub(2),
                rect.height.saturating_sub(2),
            ),
        }
    }

    pub const fn is_structured(self) -> bool {
        matches!(self, Self::Structured)
    }

    pub const fn is_chromatic(self) -> bool {
        matches!(self, Self::Chromatic)
    }

    pub const fn is_hybrid(self) -> bool {
        matches!(self, Self::Hybrid)
    }

    pub const fn for_profile(profile: &graticule_canvas::TerminalProfile) -> Self {
        match profile.color_standard {
            graticule_canvas::ColorStandard::DirectColor
            | graticule_canvas::ColorStandard::Indexed256 => Self::Chromatic,
            graticule_canvas::ColorStandard::Ansi16 => Self::Hybrid,
            graticule_canvas::ColorStandard::Monochrome => Self::Structured,
        }
    }
}

/// The overlay layer a modal belongs to, as the reader sees it.
///
/// Each tier has one framing signature, applied by [`modal_frame`] and
/// [`Theme::panel`] so no dialog styles its own scope:
///
/// | tier | Chromatic | Hybrid / Structured |
/// | --- | --- | --- |
/// | `App` | borderless panel, highest surface lift (`+7.5%` dark / `+6.5%` light) | double border (`╔═╗`, ASCII `+=+`) |
/// | `Thread` | borderless panel, mid surface lift (`+3.5%` dark / `+3.0%` light) | plain border |
/// | `Scene` | borderless panel, base `panel_bg` | plain border in the muted tone |
///
/// Heaviest to lightest reads as "the whole client is paused" to "a helper of
/// this view". `Neutral` is the untiered frame, for surfaces painted outside the
/// overlay layers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ModalTier {
    #[default]
    Neutral,
    /// About the client: blocks the whole frame.
    App,
    /// About one thread: travels with its tab.
    Thread,
    /// About the scene in view: ends when the view changes.
    Scene,
}

impl Theme {
    /// This theme, painting a surface of `tier`. Not a colour: the
    /// overlay pipeline sets it on the copy it hands a modal, so the frame tells
    /// the reader what the surface is about without any dialog styling itself.
    /// [`ModalTier::Neutral`] everywhere else.
    pub const fn with_modal_tier(mut self, tier: ModalTier) -> Self {
        self.modal_tier = tier;
        self
    }
}

/// The frame of an app-tier modal on a bordered terminal: double rules. They
/// read heavier than the plain frame and, unlike heavy box drawing (`┏━┓`),
/// are in the CP437 repertoire every Linux VT console font carries.
static DOUBLE_GLYPHS: graticule_canvas::GlyphSet = graticule_canvas::GlyphSet {
    border_v: "║",
    border_h: "═",
    corner_tl: "╔",
    corner_tr: "╗",
    corner_bl: "╚",
    corner_br: "╝",
    ..graticule_canvas::UNICODE_GLYPHS
};

/// The ASCII frame of an app-tier modal: `=` rules make it read heavier than
/// the plain `-` one without any glyph the console cannot draw.
static ASCII_HEAVY_GLYPHS: graticule_canvas::GlyphSet = graticule_canvas::GlyphSet {
    border_h: "=",
    ..graticule_canvas::ASCII_GLYPHS
};

/// The border glyphs and tone a bordered (Hybrid / Structured) modal frame of
/// `theme.modal_tier` is drawn with.
fn tiered_border(
    block: RtBlock<'static>,
    theme: &Theme,
    plain: graticule_canvas::BorderType,
) -> RtBlock<'static> {
    match theme.modal_tier {
        ModalTier::App if plain == graticule_canvas::BorderType::Ascii => {
            block.glyph_set(&ASCII_HEAVY_GLYPHS)
        }
        ModalTier::App => block.glyph_set(&DOUBLE_GLYPHS),
        ModalTier::Scene => block
            .border_type(plain)
            .border_style(Style::default().fg(theme.muted())),
        ModalTier::Neutral | ModalTier::Thread => block.border_type(plain),
    }
}

/// Semantic hierarchy level of a visual surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ElevationLevel {
    /// Base application background (lowest level).
    #[default]
    Surface,
    /// Elevated cards, tools, message disclosures, code regions.
    Card,
    /// Prominent panels, inputs, docks, sidebars.
    Panel,
    /// Floating sheets, modals, dialogs, overlays (highest level).
    Overlay,
}

/// Declarative elevation container managing background and framing per archetype.
pub struct ElevationContainer {
    level: ElevationLevel,
    focused: bool,
}

impl ElevationContainer {
    /// Create a new container with the specified elevation level.
    pub fn new(level: ElevationLevel) -> Self {
        Self {
            level,
            focused: false,
        }
    }

    /// Convenience constructor for Card elevation (code blocks, tool steps).
    pub fn card() -> Self {
        Self::new(ElevationLevel::Card)
    }

    /// Convenience constructor for Panel elevation (docks, sidebars).
    pub fn panel() -> Self {
        Self::new(ElevationLevel::Panel)
    }

    /// Convenience constructor for Overlay elevation (floating modals, dialogs).
    pub fn overlay() -> Self {
        Self::new(ElevationLevel::Overlay)
    }

    /// Mark this container as currently focused (triggers DEC VT100 reverse video in Structured mode).
    pub fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    /// Render container into frame and return the safe inner content area.
    pub fn render(self, frame: &mut Frame, area: Rect, theme: &Theme) -> Rect {
        if area.width == 0 || area.height == 0 {
            return area;
        }

        match theme.elevation {
            crate::elevation::ElevationArchetype::Chromatic => {
                let bg = match self.level {
                    ElevationLevel::Surface => theme.surface(),
                    ElevationLevel::Card => theme.code_bg,
                    ElevationLevel::Panel => theme.panel(),
                    ElevationLevel::Overlay => theme.panel(),
                };
                let style = if self.focused {
                    Style::default().bg(bg).fg(theme.text)
                } else {
                    Style::default().bg(bg)
                };
                frame.render_widget(&mut RtBlock::default().style(style), area);
                area
            }
            crate::elevation::ElevationArchetype::Structured => {
                let mut style = Style::default().fg(theme.text).bg(theme.surface());
                if self.focused {
                    style = style.add_modifier(Modifier::REVERSE);
                }
                let mut block = RtBlock::default()
                    .borders(graticule_canvas::Borders::ALL)
                    .border_type(border_type_for_glyphs(&theme.glyphs))
                    .style(style);
                let inner = block.inner(area);
                frame.render_widget(&mut block, area);
                inner
            }
            crate::elevation::ElevationArchetype::Hybrid => {
                let bg = match self.level {
                    ElevationLevel::Surface => theme.surface(),
                    ElevationLevel::Card => theme.code_bg,
                    ElevationLevel::Panel => theme.panel(),
                    ElevationLevel::Overlay => theme.panel(),
                };
                let mut style = Style::default().bg(bg).fg(theme.text);
                if self.focused {
                    style = style.add_modifier(Modifier::BOLD);
                }
                if self.level == ElevationLevel::Overlay || self.level == ElevationLevel::Panel {
                    let mut block = RtBlock::default()
                        .borders(graticule_canvas::Borders::ALL)
                        .border_type(graticule_canvas::BorderType::Plain)
                        .style(style);
                    let inner = block.inner(area);
                    frame.render_widget(&mut block, area);
                    inner
                } else {
                    frame.render_widget(&mut RtBlock::default().style(style), area);
                    area
                }
            }
        }
    }
}

pub fn border_type_for_glyphs(glyphs: &graticule_canvas::GlyphSet) -> graticule_canvas::BorderType {
    if glyphs.corner_tl == "+" {
        graticule_canvas::BorderType::Ascii
    } else {
        graticule_canvas::BorderType::Plain
    }
}

/// An elevated panel container: under `Chromatic`, a borderless solid-bg panel
/// (distinguished by surface background alone, matching [`modal_frame`]); under
/// `Hybrid` / `Structured` (ANSI-16 / Monochrome / Linux VT), an explicit full
/// ASCII/Unicode bounding box.
pub fn panel_block(theme: &Theme, bar_color: Color, bg: Color) -> RtBlock<'static> {
    match theme.elevation {
        crate::elevation::ElevationArchetype::Structured => RtBlock::default()
            .borders(graticule_canvas::Borders::ALL)
            .border_type(border_type_for_glyphs(&theme.glyphs))
            .border_style(Style::default().fg(theme.text))
            .style(Style::default().bg(bg)),
        crate::elevation::ElevationArchetype::Hybrid => RtBlock::default()
            .borders(graticule_canvas::Borders::ALL)
            .border_type(graticule_canvas::BorderType::Plain)
            .border_style(Style::default().fg(bar_color))
            .style(Style::default().bg(bg)),
        crate::elevation::ElevationArchetype::Chromatic => {
            RtBlock::default().style(Style::default().bg(bg))
        }
    }
}

/// Section rects produced by [`modal_frame`]: the header and footer are
/// `Option`al (omitted when the modal asked for none), and `body` is always
/// present and flexes to fill whatever the header/footer leave behind.
pub struct ModalFrame {
    pub header: Option<Rect>,
    pub body: Rect,
    pub footer: Option<Rect>,
}

/// Render the unified modal title into the header rect produced by
/// [`modal_frame`]. This is the single place every centered modal's
/// `brand + BOLD` title is painted, so the header style no longer needs to be
/// repeated per-component. The two-line variants (a muted breadcrumb followed
/// by a brand title, e.g. `Configuration › Layout`) pass the parts via
/// [`HeaderPart`]; the common case is a single [`HeaderPart::title`].
pub fn modal_header(frame: &mut Frame, header: Option<Rect>, title: &str, theme: &Theme) {
    modal_header_parts(frame, header, &[HeaderPart::title(title)], theme);
}

/// A styled segment of a modal header line, laid out left-to-right.
#[derive(Clone, Copy)]
pub enum HeaderPart<'a> {
    /// The primary title: `brand` color, bold.
    Title(&'a str),
    /// A leading/trailing muted segment (e.g. the `Configuration › ` breadcrumb
    /// or `← ` back affordance). `accent` makes it the brand tone instead.
    Text { text: &'a str, accent: bool },
    /// An active in-flight indicator (e.g. a refreshing spinner glyph):
    /// `theme.running()`, bold (`[INV-TUI-COLOR-04]`).
    Running(&'a str),
}

impl<'a> HeaderPart<'a> {
    pub const fn title(text: &'a str) -> Self {
        HeaderPart::Title(text)
    }

    pub const fn running(text: &'a str) -> Self {
        HeaderPart::Running(text)
    }
}

/// Paint a multi-part modal header line (`[prefix, title, suffix]`) into
/// `header` left-to-right. Empty spans and `None` headers are no-ops.
pub fn modal_header_parts(
    frame: &mut Frame,
    header: Option<Rect>,
    parts: &[HeaderPart<'_>],
    theme: &Theme,
) {
    let Some(header) = header else { return };
    let mut spans: Vec<Span<'static>> = Vec::with_capacity(parts.len());
    for part in parts {
        match *part {
            HeaderPart::Title(title) => {
                spans.push(Span::styled(
                    title.to_string(),
                    Style::default()
                        .fg(theme.brand())
                        .add_modifier(Modifier::BOLD),
                ));
            }
            HeaderPart::Text { text, accent } => {
                let fg = if accent { theme.brand() } else { theme.muted() };
                spans.push(Span::styled(text.to_string(), Style::default().fg(fg)));
            }
            HeaderPart::Running(text) => {
                spans.push(Span::styled(
                    text.to_string(),
                    Style::default()
                        .fg(theme.running())
                        .add_modifier(Modifier::BOLD),
                ));
            }
        }
    }
    frame.render_widget(&mut Paragraph::new(Line::from(spans)), header);
}

/// The content rect [`modal_frame`] lays its sections out in: inside the
/// border (Hybrid / Structured) or the padding (Chromatic).
pub fn modal_inner(area: Rect, theme: &Theme) -> Rect {
    match theme.elevation {
        crate::elevation::ElevationArchetype::Structured
        | crate::elevation::ElevationArchetype::Hybrid => RtBlock::default()
            .borders(graticule_canvas::Borders::ALL)
            .inner(area)
            .inner(Margin {
                horizontal: 1,
                vertical: 0,
            }),
        crate::elevation::ElevationArchetype::Chromatic => area.inner(Margin {
            horizontal: MODAL_INNER_H_PADDING,
            vertical: MODAL_INNER_V_PADDING,
        }),
    }
}

/// The gap kept between a modal's own header content and the context label.
const CONTEXT_LABEL_GAP: u16 = 2;
/// The narrowest context label worth painting: below this it is a fragment.
const CONTEXT_LABEL_MIN_WIDTH: u16 = 6;

/// Paint the orientation cue of a tiered modal: the context it is
/// about (`label`, e.g. the thread's title), muted and right-aligned on the
/// header row of the modal `modal_frame` drew at `area`.
///
/// The header row belongs to the dialog, so the label only takes the space the
/// dialog left free: it is truncated to fit after the rightmost cell the header
/// already painted, and omitted when even a short fragment would not fit.
///
/// `overflow` is the label's own identity rule: a title keeps its head
/// ([`Overflow::End`](crate::components::overflow::Overflow::End)), a
/// breadcrumb keeps its leaf ([`Overflow::Start`](crate::components::overflow::Overflow::Start)).
pub fn modal_context_label(
    frame: &mut Frame,
    area: Rect,
    label: &str,
    overflow: crate::components::overflow::Overflow,
    theme: &Theme,
) {
    let inner = modal_inner(area, theme);
    if label.is_empty() || inner.width == 0 || inner.height == 0 {
        return;
    }
    let y = inner.y;
    let painted = |x: u16| {
        frame
            .cell(x, y)
            .is_some_and(|c| c.symbol.as_str().trim() != "")
    };
    // Every modal header starts with its title at the content edge. A row that
    // does not is not a header (a rect that is not a `modal_frame` area, or a
    // frame drawn without one), and the cue would land in the dialog's body.
    if !painted(inner.x) {
        return;
    }
    let occupied_end = (inner.x..inner.right())
        .rev()
        .find(|&x| painted(x))
        .map_or(inner.x, |x| x + 1 + CONTEXT_LABEL_GAP);
    let room = inner.right().saturating_sub(occupied_end);
    if room < CONTEXT_LABEL_MIN_WIDTH {
        return;
    }
    let text = crate::components::overflow::fit_with(
        label,
        room as usize,
        overflow,
        theme.glyphs.ellipsis,
    )
    .text;
    let width = unicode_width::UnicodeWidthStr::width(text.as_str()) as u16;
    let x = inner.right().saturating_sub(width);
    let style = Style::default().fg(theme.muted()).bg(theme.panel());
    frame.put(x, y, style, &text);
}

/// Every centered modal goes through this so the panel style lives in one
/// place: under Chromatic archetype, a borderless solid-bg panel with
/// `MODAL_INNER_H_PADDING`/`MODAL_INNER_V_PADDING` inner padding; under Structured
/// and Hybrid archetypes, an explicit standard border plus padding.
/// Then a vertical split into optional `header` (1 row) / `body` (flex) / optional
/// 1-row gap + `footer` (1 row). The caller renders its own header / body /
/// footer content into the returned rects.
pub fn modal_frame(
    frame: &mut Frame,
    area: Rect,
    theme: &Theme,
    header: bool,
    footer: bool,
) -> ModalFrame {
    frame.render_widget(&mut Clear::default(), area);

    match theme.elevation {
        crate::elevation::ElevationArchetype::Structured
        | crate::elevation::ElevationArchetype::Hybrid => {
            let plain = if theme.elevation.is_structured() {
                border_type_for_glyphs(&theme.glyphs)
            } else {
                graticule_canvas::BorderType::Plain
            };
            let block = RtBlock::default()
                .borders(graticule_canvas::Borders::ALL)
                .style(Style::default().fg(theme.text).bg(theme.panel()));
            let mut block = tiered_border(block, theme, plain);
            frame.render_widget(&mut block, area);
        }
        crate::elevation::ElevationArchetype::Chromatic => {
            frame.render_widget(
                &mut RtBlock::default().style(Style::default().bg(theme.panel())),
                area,
            );
        }
    }
    let inner = modal_inner(area, theme);

    // Tagged constraints so we can map split chunks back to sections:
    // 0 = header, 4 = gap after header, 1 = body, 2 = gap before footer,
    // 3 = footer. Both gaps are 1 row so the body always sits one blank line
    // below the header and one above the footer — regardless of which sections
    // a modal asks for.
    let mut tagged: Vec<(u8, Constraint)> = Vec::new();
    if header {
        tagged.push((0, Constraint::Length(1)));
        tagged.push((4, Constraint::Length(1)));
    }
    tagged.push((1, Constraint::Min(0)));
    if footer {
        tagged.push((2, Constraint::Length(1)));
        tagged.push((3, Constraint::Length(1)));
    }
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints(tagged.iter().map(|(_, c)| *c))
        .split(inner);

    let mut out = ModalFrame {
        header: None,
        body: inner,
        footer: None,
    };
    for (i, (tag, _)) in tagged.iter().enumerate() {
        match tag {
            0 => out.header = Some(chunks[i]),
            1 => out.body = chunks[i],
            3 => out.footer = Some(chunks[i]),
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use graticule_canvas::Rect;

    #[test]
    fn elevation_container_chromatic_vs_structured() {
        let theme_chromatic = Theme::default();
        assert_eq!(theme_chromatic.elevation, ElevationArchetype::Chromatic);
        let mut grid = graticule_canvas::CellGrid::new(20, 10);
        let mut damage = graticule_canvas::Damage::new(10);
        let mut frame = Frame::new(&mut grid, &mut damage);
        let area = Rect::new(0, 0, 20, 10);
        let inner = ElevationContainer::panel().render(&mut frame, area, &theme_chromatic);
        assert_eq!(inner, area);

        let theme_mono = Theme::monochrome();
        assert_eq!(theme_mono.elevation, ElevationArchetype::Structured);
        let mut grid_mono = graticule_canvas::CellGrid::new(20, 10);
        let mut damage_mono = graticule_canvas::Damage::new(10);
        let mut frame_mono = Frame::new(&mut grid_mono, &mut damage_mono);
        let inner_mono = ElevationContainer::panel().render(&mut frame_mono, area, &theme_mono);
        assert_eq!(inner_mono, Rect::new(1, 1, 18, 8));

        assert_eq!(grid_mono.get(0, 0).unwrap().symbol.as_str(), "+");
        assert_eq!(grid_mono.get(1, 0).unwrap().symbol.as_str(), "-");
        assert_eq!(grid_mono.get(0, 1).unwrap().symbol.as_str(), "|");
    }

    #[test]
    fn elevation_container_focused_reverse_video() {
        let theme_mono = Theme::monochrome();
        let mut grid = graticule_canvas::CellGrid::new(10, 5);
        let mut damage = graticule_canvas::Damage::new(5);
        let mut frame = Frame::new(&mut grid, &mut damage);
        let area = Rect::new(0, 0, 10, 5);
        ElevationContainer::card()
            .focused(true)
            .render(&mut frame, area, &theme_mono);

        let tl_cell = grid.get(0, 0).unwrap();
        assert!(tl_cell.style.add.contains(Modifier::REVERSE));
    }

    #[test]
    fn modal_frame_renders_structured_borders_on_monochrome() {
        let theme_mono = Theme::monochrome();
        let mut grid = graticule_canvas::CellGrid::new(40, 15);
        let mut damage = graticule_canvas::Damage::new(15);
        let mut frame = Frame::new(&mut grid, &mut damage);
        let area = Rect::new(5, 2, 30, 10);

        let mf = modal_frame(&mut frame, area, &theme_mono, true, true);
        assert!(mf.header.is_some());
        assert!(mf.footer.is_some());

        assert_eq!(grid.get(5, 2).unwrap().symbol.as_str(), "+");
        assert_eq!(grid.get(6, 2).unwrap().symbol.as_str(), "-");
        assert_eq!(grid.get(5, 3).unwrap().symbol.as_str(), "|");
        assert_eq!(grid.get(34, 11).unwrap().symbol.as_str(), "+");
    }

    fn framed(theme: &Theme, tier: ModalTier) -> graticule_canvas::CellGrid {
        let theme = theme.with_modal_tier(tier);
        let mut grid = graticule_canvas::CellGrid::new(40, 12);
        let mut damage = graticule_canvas::Damage::new(12);
        let mut frame = Frame::new(&mut grid, &mut damage);
        modal_frame(&mut frame, Rect::new(2, 1, 30, 10), &theme, true, true);
        grid
    }

    #[test]
    fn chromatic_tiers_distinguish_by_background_without_guide_lines() {
        // Under Chromatic, every modal tier is a borderless panel — no top
        // rule or left bar — and layers separate by stepped background
        // elevation (`App` > `Thread` > `Scene` == `Neutral` on dark schemes,
        // and reversed luminance direction on light schemes).
        let custom = crate::color_scheme::ColorSchemeConfig::default();
        for scheme in Theme::available_color_schemes() {
            let theme = Theme::from_color_scheme(&scheme.id, &custom);
            if theme.elevation != ElevationArchetype::Chromatic {
                continue;
            }
            let app = framed(&theme, ModalTier::App);
            let thread = framed(&theme, ModalTier::Thread);
            let scene = framed(&theme, ModalTier::Scene);
            let neutral = framed(&theme, ModalTier::Neutral);

            for (tier, grid) in [
                (ModalTier::App, &app),
                (ModalTier::Thread, &thread),
                (ModalTier::Scene, &scene),
                (ModalTier::Neutral, &neutral),
            ] {
                let expected_bg = theme.with_modal_tier(tier).panel();
                assert_eq!(
                    grid.get(10, 1).unwrap().symbol.as_str(),
                    " ",
                    "{}: {tier:?} top edge must be borderless",
                    scheme.id
                );
                assert_eq!(
                    grid.get(2, 5).unwrap().symbol.as_str(),
                    " ",
                    "{}: {tier:?} left edge must be borderless",
                    scheme.id
                );
                assert_eq!(
                    grid.get(10, 1).unwrap().style.bg,
                    expected_bg,
                    "{}: {tier:?} top cell bg",
                    scheme.id
                );
                assert_eq!(
                    grid.get(2, 5).unwrap().style.bg,
                    expected_bg,
                    "{}: {tier:?} left cell bg",
                    scheme.id
                );
            }

            let app_bg = theme.with_modal_tier(ModalTier::App).panel();
            let thread_bg = theme.with_modal_tier(ModalTier::Thread).panel();
            let scene_bg = theme.with_modal_tier(ModalTier::Scene).panel();
            let neutral_bg = theme.with_modal_tier(ModalTier::Neutral).panel();
            assert_eq!(scene_bg, neutral_bg, "{}: scene == neutral", scheme.id);
            assert_ne!(app_bg, thread_bg, "{}: app != thread", scheme.id);
            assert_ne!(thread_bg, scene_bg, "{}: thread != scene", scheme.id);

            let lum = crate::theme::color_math::luminance;
            if lum(scene_bg) > 150.0 {
                // Light scheme: higher tier steps darker toward ink.
                assert!(
                    lum(app_bg) < lum(thread_bg) && lum(thread_bg) < lum(scene_bg),
                    "{}: light tiers must step monotonically",
                    scheme.id
                );
            } else {
                // Dark scheme: higher tier steps brighter toward text.
                assert!(
                    lum(app_bg) > lum(thread_bg) && lum(thread_bg) > lum(scene_bg),
                    "{}: dark tiers must step monotonically",
                    scheme.id
                );
            }
        }
    }

    #[test]
    fn bordered_tiers_grade_border_weight_and_tone() {
        let theme = Theme::monochrome();
        assert_eq!(
            framed(&theme, ModalTier::App)
                .get(10, 1)
                .unwrap()
                .symbol
                .as_str(),
            "="
        );
        assert_eq!(
            framed(&theme, ModalTier::Thread)
                .get(10, 1)
                .unwrap()
                .symbol
                .as_str(),
            "-"
        );

        let hybrid = Theme {
            elevation: ElevationArchetype::Hybrid,
            ..Theme::default()
        };
        let app = framed(&hybrid, ModalTier::App);
        assert_eq!(app.get(10, 1).unwrap().symbol.as_str(), "═");
        assert_eq!(app.get(2, 1).unwrap().symbol.as_str(), "╔");
        assert_eq!(app.get(2, 5).unwrap().symbol.as_str(), "║");
        let scene = framed(&hybrid, ModalTier::Scene);
        assert_eq!(scene.get(10, 1).unwrap().symbol.as_str(), "─");
        assert_eq!(scene.get(10, 1).unwrap().style.fg, hybrid.muted());
    }

    #[test]
    fn the_context_label_takes_only_the_header_space_left_free() {
        let theme = Theme::default();
        let mut grid = graticule_canvas::CellGrid::new(40, 12);
        let mut damage = graticule_canvas::Damage::new(12);
        let mut frame = Frame::new(&mut grid, &mut damage);
        let area = Rect::new(0, 0, 40, 10);
        let f = modal_frame(&mut frame, area, &theme, true, true);
        modal_header(&mut frame, f.header, "Tools", &theme);
        modal_context_label(
            &mut frame,
            area,
            "fix the login bug please",
            crate::components::overflow::Overflow::End,
            &theme,
        );
        let row: String = (0..40)
            .map(|x| grid.get(x, 1).unwrap().symbol.as_str().to_string())
            .collect();
        assert!(row.contains("Tools"), "{row:?}");
        assert!(
            row.trim_end().ends_with("please") || row.contains('…'),
            "{row:?}"
        );
        let label_x = row.find('f').unwrap();
        assert!(label_x >= 3 + "Tools".len() + 2, "keeps its gap: {row:?}");
        assert_eq!(grid.get(label_x as u16, 1).unwrap().style.fg, theme.muted());

        // A header that already fills its row leaves no room: no label.
        let mut grid = graticule_canvas::CellGrid::new(40, 12);
        let mut damage = graticule_canvas::Damage::new(12);
        let mut frame = Frame::new(&mut grid, &mut damage);
        let f = modal_frame(&mut frame, area, &theme, true, true);
        modal_header(
            &mut frame,
            f.header,
            "A header that spans the row!!",
            &theme,
        );
        modal_context_label(
            &mut frame,
            area,
            "thread",
            crate::components::overflow::Overflow::End,
            &theme,
        );
        let row: String = (0..40)
            .map(|x| grid.get(x, 1).unwrap().symbol.as_str().to_string())
            .collect();
        assert!(!row.contains("thread"), "{row:?}");
    }

    #[test]
    fn header_part_running_paints_in_running_hue_and_bold() {
        let theme = Theme::default();
        let mut grid = graticule_canvas::CellGrid::new(30, 1);
        let mut damage = graticule_canvas::Damage::new(1);
        let mut frame = Frame::new(&mut grid, &mut damage);
        let parts = [
            HeaderPart::title("Models"),
            HeaderPart::Text {
                text: "  ",
                accent: false,
            },
            HeaderPart::running("⠋"),
        ];
        modal_header_parts(&mut frame, Some(Rect::new(0, 0, 30, 1)), &parts, &theme);
        let spin_cell = grid.get(8, 0).unwrap();
        assert_eq!(spin_cell.symbol.as_str(), "⠋");
        assert_eq!(spin_cell.style.fg, theme.running());
        assert!(spin_cell.style.add.contains(Modifier::BOLD));
    }

    #[test]
    fn panel_block_is_borderless_under_chromatic_and_boxed_under_structured() {
        let area = Rect::new(0, 0, 20, 6);

        let theme = Theme::default();
        let mut grid = graticule_canvas::CellGrid::new(20, 6);
        let mut damage = graticule_canvas::Damage::new(6);
        let mut frame = Frame::new(&mut grid, &mut damage);
        frame.render_widget(&mut panel_block(&theme, theme.warn(), theme.panel()), area);
        assert_eq!(grid.get(0, 0).unwrap().symbol.as_str(), " ");
        assert_eq!(grid.get(0, 3).unwrap().symbol.as_str(), " ");
        assert_eq!(grid.get(0, 3).unwrap().style.bg, theme.panel());

        let mono = Theme::monochrome();
        let mut mono_grid = graticule_canvas::CellGrid::new(20, 6);
        let mut mono_damage = graticule_canvas::Damage::new(6);
        let mut mono_frame = Frame::new(&mut mono_grid, &mut mono_damage);
        mono_frame.render_widget(&mut panel_block(&mono, mono.warn(), mono.panel()), area);
        assert_eq!(mono_grid.get(0, 0).unwrap().symbol.as_str(), "+");
        assert_eq!(mono_grid.get(0, 3).unwrap().symbol.as_str(), "|");
    }
}

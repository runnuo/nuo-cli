//! Header chrome tests, split by tier ( two-tier head band).

pub(crate) use super::*;

fn render_row1(width: u16, tab_bar: TabBarProps<'_>) -> String {
    let cells = render_row1_cells(width, tab_bar, &Theme::default());
    cells.iter().map(|c| c.symbol.as_str()).collect()
}

fn render_row1_cells(
    width: u16,
    tab_bar: TabBarProps<'_>,
    theme: &Theme,
) -> Vec<graticule_canvas::Cell> {
    let mut terminal = graticule_canvas::TestTerminal::new(width, 1);
    terminal.draw(|frame| {
        draw_tab_bar(frame, frame.area(), &tab_bar, theme);
    });
    terminal.buffer().cells().to_vec()
}

fn render_row2(width: u16, hints: ViewHints<'_>) -> String {
    render_row2_with_context(width, hints, None)
}

fn render_row2_with_context(
    width: u16,
    hints: ViewHints<'_>,
    context: Option<ThreadContext<'_>>,
) -> String {
    let cells = render_row2_cells(width, hints, context, &Theme::default());
    cells.iter().map(|c| c.symbol.as_str()).collect()
}

fn render_row2_cells(
    width: u16,
    hints: ViewHints<'_>,
    context: Option<ThreadContext<'_>>,
    theme: &Theme,
) -> Vec<graticule_canvas::Cell> {
    let mut terminal = graticule_canvas::TestTerminal::new(width, 1);
    terminal.draw(|frame| {
        draw_scene_bar(frame, frame.area(), &hints, context.as_ref(), theme);
    });
    terminal.buffer().cells().to_vec()
}

fn render_thread_row(width: u16, title: Option<&str>, context: ThreadContext<'_>) -> String {
    render_thread_row_with_theme(width, title, context, &Theme::default())
}

fn render_thread_row_with_theme(
    width: u16,
    title: Option<&str>,
    context: ThreadContext<'_>,
    theme: &Theme,
) -> String {
    render_row2_cells(
        width,
        ViewHints {
            kind: SceneKind::Thread,
            context: title,
            ..hints(SceneKind::Thread)
        },
        Some(context),
        theme,
    )
    .iter()
    .map(|c| c.symbol.as_str())
    .collect()
}

fn hints<'a>(kind: ViewKind) -> ViewHints<'a> {
    ViewHints::simple(kind)
}

#[test]
fn header_tiers_exhibit_distinct_micro_elevation_ladder() {
    let theme = Theme::default();
    assert_ne!(
        theme.tabbar_bg(),
        theme.scenebar_bg(),
        "tier 1 tabbar background must differ from tier 2 scenebar"
    );

    let (r0, g0, b0) = match theme.surface() {
        graticule_canvas::Color::Rgb(r, g, b) => (r, g, b),
        _ => panic!("RGB expected"),
    };
    let (r1, g1, b1) = match theme.tabbar_bg() {
        graticule_canvas::Color::Rgb(r, g, b) => (r, g, b),
        _ => panic!("RGB expected"),
    };
    let (r2, g2, b2) = match theme.scenebar_bg() {
        graticule_canvas::Color::Rgb(r, g, b) => (r, g, b),
        _ => panic!("RGB expected"),
    };

    // Monotonic top-heavy elevation ladder: TabBar (client chrome) > SceneBar (bridge) > Canvas
    assert!(
        r1 > r2 && r2 > r0,
        "tabbar must step down through scenebar to surface: r1={r1}, r2={r2}, r0={r0}"
    );
    assert!(
        g1 > g2 && g2 > g0,
        "tabbar must step down through scenebar to surface: g1={g1}, g2={g2}, g0={g0}"
    );
    assert!(
        b1 > b2 && b2 > b0,
        "tabbar must step down through scenebar to surface: b1={b1}, b2={b2}, b0={b0}"
    );
    assert!(
        r1.saturating_sub(r2) >= 6,
        "tabbar and scenebar must have perceptible contrast: r1={r1}, r2={r2}"
    );
    assert!(
        r2.saturating_sub(r0) >= 5,
        "scenebar and surface must have perceptible contrast: r2={r2}, r0={r0}"
    );
}

mod scene_bar;
mod scene_capability;
mod tab_bar;
mod thread_bar;

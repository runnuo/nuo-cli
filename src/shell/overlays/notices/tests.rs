use super::*;
use nuo_view::model::log::NoticeOrigin;

fn notice(status: LineStatus, topic: &str, text: &str, at_ms: u64) -> SurfaceLine {
    SurfaceLine::disclosure(status, text, at_ms).with_label(topic)
}

fn all_text(terminal: &graticule::TestTerminal) -> String {
    let buf = terminal.buffer();
    let area = buf.area();
    let mut out = String::new();
    for y in 0..area.height {
        for x in 0..area.width {
            if let Some(cell) = buf.get(x, y) {
                out.push_str(&cell.symbol);
            }
        }
        out.push('\n');
    }
    out
}

#[test]
fn notices_modal_renders_compact_list_without_left_guide_bar() {
    let theme = Theme::default();
    let lines = vec![
        notice(
            LineStatus::Failed,
            "backend",
            "link down",
            1_700_000_000_000,
        ),
        notice(
            LineStatus::Warn,
            "images",
            "image withheld",
            1_700_000_060_000,
        )
        .with_origin(NoticeOrigin::thread("sess-1", "fix-auth")),
    ];
    let mut dialog = NoticesDialog {
        index: 0,
        ..Default::default()
    };
    let mut layout_map = LayoutMap::default();
    let mut terminal = graticule::TestTerminal::new(100, 30);
    terminal.draw(|f| {
        draw_notices_modal(
            f,
            f.area(),
            &lines,
            Some("sess-1"),
            &mut dialog,
            &theme,
            crate::shell::render::test_time_format(),
            &SelectionState::None,
            &mut layout_map,
        );
    });
    let text = all_text(&terminal);
    assert!(text.contains("Notices"), "header names the surface: {text}");
    assert!(text.contains("1/2"), "header shows compact index: {text}");
    assert!(
        text.contains("2 faults"),
        "header counts active faults: {text}"
    );
    assert!(text.contains("backend"), "renders first topic: {text}");
    assert!(text.contains("link down"), "renders first title: {text}");
    assert!(text.contains("images"), "renders second topic: {text}");
    assert!(
        text.contains("fix-auth"),
        "renders thread origin label: {text}"
    );
    assert!(
        !text.contains('▌'),
        "foreign left guide bar must never be painted: {text}"
    );
    assert!(
        !text.contains("───") && !text.contains("Notices & Disclosures"),
        "minimalist layout uses clean columns without divider lines: {text}"
    );
    // Newest-first: `images` (index 1 in append order) appears above `backend` (index 0).
    let pos_images = text.find("images").expect("images present");
    let pos_backend = text.find("backend").expect("backend present");
    assert!(
        pos_images < pos_backend,
        "newest notice must appear first in list: {text}"
    );
}

#[test]
fn single_notice_panel_is_content_sized_not_hardcoded_24_rows() {
    let theme = Theme::default();
    let lines = vec![notice(
        LineStatus::Warn,
        "retry",
        "retry 1 of 3 — timeout",
        1_700_000_000_000,
    )];
    let mut dialog = NoticesDialog::default();
    let mut layout_map = LayoutMap::default();
    let mut terminal = graticule::TestTerminal::new(100, 30);
    let mut modal_rect = Rect::default();
    terminal.draw(|f| {
        modal_rect = draw_notices_modal(
            f,
            f.area(),
            &lines,
            None,
            &mut dialog,
            &theme,
            crate::shell::render::test_time_format(),
            &SelectionState::None,
            &mut layout_map,
        );
    });
    assert!(
        modal_rect.height < 16,
        "1-item modal should be compact and content-sized, got height={}",
        modal_rect.height
    );
}

#[test]
fn detail_view_uses_breadcrumb_and_never_duplicates_headline() {
    let theme = Theme::default();
    let long = "Failed to open link https://example.test/a/very/long/path: permission denied by the operating system";
    let lines = vec![
        notice(LineStatus::Failed, "link", long, 1_700_000_000_000)
            .with_detail("errno=13 (EACCES)"),
    ];
    let mut dialog = NoticesDialog {
        detail: true,
        ..Default::default()
    };
    let mut layout_map = LayoutMap::default();
    let mut terminal = graticule::TestTerminal::new(100, 30);
    terminal.draw(|f| {
        draw_notices_modal(
            f,
            f.area(),
            &lines,
            None,
            &mut dialog,
            &theme,
            crate::shell::render::test_time_format(),
            &SelectionState::None,
            &mut layout_map,
        );
    });
    let text = all_text(&terminal);
    assert!(
        text.contains("Notices") && text.contains("›") && text.contains("link"),
        "detail header uses canonical breadcrumb: {text}"
    );
    assert!(
        text.contains("permission") && text.contains("denied"),
        "full title is wrapped in detail view: {text}"
    );
    assert!(
        text.contains("errno=13 (EACCES)"),
        "technical detail body is rendered: {text}"
    );
    assert_eq!(
        text.matches("Failed to open link").count(),
        1,
        "detail view must never duplicate the headline: {text}"
    );
    assert!(
        !text.contains('▌') && !text.contains("┌ Detail:") && !text.contains('│'),
        "detail view has no left guide bar or box-drawing clutter: {text}"
    );
}

#[test]
fn filter_restricts_visible_notices_by_fault_and_thread() {
    let lines = [
        notice(LineStatus::Info, "command", "/status", 1)
            .with_origin(NoticeOrigin::thread("t-1", "alpha")),
        notice(LineStatus::Warn, "retry", "retry 1 of 3", 2)
            .with_origin(NoticeOrigin::thread("t-2", "beta")),
        notice(LineStatus::Warn, "retry", "recovered", 3)
            .with_origin(NoticeOrigin::thread("t-1", "alpha"))
            .with_resolved(true),
    ];

    assert_eq!(
        visible_notice_indices(lines.iter(), NoticesFilter::All, Some("t-1")),
        vec![2, 1, 0]
    );
    assert_eq!(
        visible_notice_indices(lines.iter(), NoticesFilter::Faults, Some("t-1")),
        vec![1],
        "resolved faults and info acks are excluded from active faults filter"
    );
    assert_eq!(
        visible_notice_indices(lines.iter(), NoticesFilter::CurrentThread, Some("t-1")),
        vec![2, 0]
    );
}

#[test]
fn an_empty_log_explains_itself_instead_of_showing_a_blank_panel() {
    let theme = Theme::default();
    let mut dialog = NoticesDialog::default();
    let mut layout_map = LayoutMap::default();
    let mut terminal = graticule::TestTerminal::new(100, 30);
    terminal.draw(|f| {
        draw_notices_modal(
            f,
            f.area(),
            &[],
            None,
            &mut dialog,
            &theme,
            crate::shell::render::test_time_format(),
            &SelectionState::None,
            &mut layout_map,
        );
    });
    let text = all_text(&terminal);
    assert!(text.contains("No operational notices"), "{text}");
}

#[test]
fn severity_band_conveys_severity_without_glyph_or_text_badge() {
    let theme = Theme::default();
    let lines = vec![
        notice(LineStatus::Failed, "a", "boom", 1),
        notice(LineStatus::Warn, "b", "degraded", 2),
        notice(LineStatus::Ok, "c", "done", 3),
    ];
    let mut dialog = NoticesDialog::default();
    let mut layout_map = LayoutMap::default();
    let mut terminal = graticule::TestTerminal::new(100, 30);
    terminal.draw(|f| {
        draw_notices_modal(
            f,
            f.area(),
            &lines,
            None,
            &mut dialog,
            &theme,
            crate::shell::render::test_time_format(),
            &SelectionState::None,
            &mut layout_map,
        );
    });
    let text = all_text(&terminal);

    assert!(text.contains("a"), "renders first topic: {text}");
    assert!(text.contains("b"), "renders second topic: {text}");
    assert!(text.contains("c"), "renders third topic: {text}");

    assert!(
        !text.contains("[ERROR]")
            && !text.contains("[WARN]")
            && !text.contains("[OK]")
            && !text.contains("[INFO]"),
        "text badges are gone: {text}"
    );
    assert!(
        !text.contains("▲") && !text.contains("ℹ"),
        "legacy raw glyphs are gone: {text}"
    );
    let buf = terminal.buffer();
    let band_bg = theme.severity_band(theme.err(), "error").bg;
    let found_band = (0..30u16)
        .any(|y| (0..100u16).any(|x| buf.get(x, y).is_some_and(|c| c.style.bg == band_bg)));
    assert!(
        found_band,
        "the severity band background must actually be painted: {band_bg:?}"
    );
}

#[test]
fn monochrome_still_names_severity_after_the_glyph_removal() {
    let theme = Theme {
        glyphs: graticule::ASCII_GLYPHS,
        ..Theme::from_color_scheme(
            "monochrome",
            &nuo_ui_primitives::color_scheme::ColorSchemeConfig::default(),
        )
    };
    assert!(!theme.severity_is_color_distinguishable());
    let lines = vec![
        notice(LineStatus::Failed, "a", "boom", 1),
        notice(LineStatus::Warn, "b", "degraded", 2),
    ];
    let mut dialog = NoticesDialog::default();
    let mut layout_map = LayoutMap::default();
    let mut terminal = graticule::TestTerminal::new(100, 30);
    terminal.draw(|f| {
        draw_notices_modal(
            f,
            f.area(),
            &lines,
            None,
            &mut dialog,
            &theme,
            crate::shell::render::test_time_format(),
            &SelectionState::None,
            &mut layout_map,
        );
    });
    let text = all_text(&terminal);
    assert!(
        text.contains("error"),
        "monochrome must name the error severity in text: {text}"
    );
    assert!(
        text.contains("warn"),
        "monochrome must name the warning severity in text: {text}"
    );
}

#[test]
fn notice_content_registers_selectable_regions_and_paints_selection() {
    use nuo_view::model::layout::{MODAL_DOC_MSG_IDX, SemanticCursor};

    let theme = Theme::default();
    let lines = vec![notice(
        LineStatus::Failed,
        "backend",
        "connection refused by upstream",
        1_700_000_000_000,
    )];
    let mut dialog = NoticesDialog::default();
    let mut layout_map = LayoutMap::default();
    let mut terminal = graticule::TestTerminal::new(100, 30);
    terminal.draw(|f| {
        draw_notices_modal(
            f,
            f.area(),
            &lines,
            None,
            &mut dialog,
            &theme,
            crate::shell::render::test_time_format(),
            &SelectionState::None,
            &mut layout_map,
        );
    });

    let region = layout_map
        .first_region_for_message(MODAL_DOC_MSG_IDX)
        .expect("notice modal body must register MODAL_DOC_MSG_IDX regions");
    assert!(region.rect.width > 0);

    // Select the first notice row (block_idx = 0) and verify selection highlight paints.
    let sel = SelectionState::Range {
        anchor: SemanticCursor::new(MODAL_DOC_MSG_IDX, 0, 0),
        head: SemanticCursor::new(MODAL_DOC_MSG_IDX, 0, 10),
    };
    layout_map = LayoutMap::default();
    terminal.draw(|f| {
        draw_notices_modal(
            f,
            f.area(),
            &lines,
            None,
            &mut dialog,
            &theme,
            crate::shell::render::test_time_format(),
            &sel,
            &mut layout_map,
        );
    });
    let buf = terminal.buffer();
    let sel_bg = theme.selected();
    let has_selection_bg = (0..30u16)
        .any(|y| (0..100u16).any(|x| buf.get(x, y).is_some_and(|c| c.style.bg == sel_bg)));
    assert!(
        has_selection_bg,
        "selected notice text must paint with theme.selected() background"
    );
}

#[test]
fn wrapping_respects_the_column_budget_including_cjk() {
    let rows = nuo_ui_primitives::text_layout::wrap_text("aaa bbb ccc ddd", 7);
    assert!(rows.iter().all(|r| r.text.trim_end().width() <= 7));
    let cjk = nuo_ui_primitives::text_layout::wrap_text("后端连接失败，请检查网络配置", 8);
    assert!(cjk.len() > 1, "CJK prose must wrap across lines: {cjk:?}");
    assert!(cjk.iter().all(|r| r.text.width() <= 8), "{cjk:?}");
}

#[test]
fn journal_mode_renders_history_header_and_hides_inbox_mutation_hints() {
    let theme = Theme::default();
    let mut dialog = NoticesDialog {
        mode: NoticesViewMode::Journal,
        journal_cache: vec![notice(
            LineStatus::Failed,
            "link",
            "persisted past failure",
            1_700_000_000_000,
        )],
        ..Default::default()
    };
    let mut layout_map = LayoutMap::default();
    let mut terminal = graticule::TestTerminal::new(100, 30);
    terminal.draw(|f| {
        draw_notices_modal(
            f,
            f.area(),
            &[],
            None,
            &mut dialog,
            &theme,
            crate::shell::render::test_time_format(),
            &SelectionState::None,
            &mut layout_map,
        );
    });
    let text = all_text(&terminal);
    assert!(
        text.contains("history"),
        "journal mode identifies itself in header: {text}"
    );
    assert!(
        text.contains("persisted past failure"),
        "journal mode renders entries even when inbox is empty: {text}"
    );
    assert!(
        text.contains("inbox") && !text.contains("dismiss") && !text.contains("clear"),
        "journal mode is read-only and offers returning to inbox: {text}"
    );
}

#[test]
fn truncation_is_width_aware_not_byte_aware() {
    let out = crate::shell::overlays::common::truncate_ellipsis("后端连接失败，请检查网络配置", 8);
    assert!(out.width() <= 8, "{out:?}");
    assert!(out.ends_with('…'));
}

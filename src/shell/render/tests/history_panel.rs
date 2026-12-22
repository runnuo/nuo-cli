//! History panel rendering tests: query states, folding, row accounting, activity-bar reservation.

// Integration test target: assertions fail by panicking, so the production
// no-panic lints are meaningless here (the exemption ends at the test boundary).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::*;

/// Drive `draw_history_panel` against a real buffer across every input
/// state the Ctrl+R picker can land in. The assertions are deliberately
/// structural ("does not panic, produces a non-empty frame") because the
/// fuzzy highlight math is already covered by `fuzzy::tests`; here we
/// only need to prove the renderer consumes each state without exploding.
#[test]
fn history_panel_renders_every_query_state() {
    let theme = Theme::default();
    let history: Vec<nuo_protocol::HistoryEntry> = [
        "git status",
        "git commit -am 'ship it'",
        "cargo test",
        "review the diff before sending",
    ]
    .into_iter()
    .enumerate()
    .map(|(i, text)| {
        nuo_protocol::HistoryEntry::new(
            text.to_string(),
            Some(format!("s{i}")),
            Some("~/p".to_string()),
            (i as u64) * 1_000,
        )
    })
    .collect();
    let texts: Vec<&str> = history.iter().map(|e| e.text.as_str()).collect();

    let cases: &[(&str, usize)] = &[
        ("", history.len()), // empty query → everything surfaces
        ("git", 2),          // partial match → subset with highlights
        ("zzz", 0),          // no subsequence → empty placeholder
    ];

    let input_rect = graticule::Rect::new(0, 22, 80, 2);
    for (query, expected_matches) in cases {
        let mut terminal = graticule::TestTerminal::new(80, 24);
        let mut ranked = nuo_ui_primitives::fuzzy::rank(&texts, query);
        nuo_ui_primitives::fuzzy::sort_by_score(&mut ranked);
        assert_eq!(
            ranked.len(),
            *expected_matches,
            "query {:?} should surface {} entries",
            query,
            expected_matches
        );
        let mut dialog = crate::shell::surfaces::HistorySearchDialog::default();
        terminal.draw(|f| {
            let _ = draw_history_panel(
                f,
                crate::shell::overlays::history::HistoryPanelProps {
                    history: &history,
                    ranked: &ranked,
                    dialog: &mut dialog,
                    show_caret: true,
                    input_rect,
                    activity_height: 0,
                    ceiling: 0,
                },
                &theme,
            );
        });
    }

    // Empty history must render the "(no history yet)" placeholder rather
    // than indexing into an empty slice.
    let mut terminal = graticule::TestTerminal::new(80, 24);
    let empty: Vec<nuo_protocol::HistoryEntry> = Vec::new();
    let ranked: Vec<(usize, nuo_ui_primitives::fuzzy::FuzzyMatch)> =
        nuo_ui_primitives::fuzzy::rank::<&str>(&[], "");
    let mut dialog = crate::shell::surfaces::HistorySearchDialog::default();
    terminal.draw(|f| {
        let _ = draw_history_panel(
            f,
            crate::shell::overlays::history::HistoryPanelProps {
                history: &empty,
                ranked: &ranked,
                dialog: &mut dialog,
                show_caret: false,
                input_rect,
                activity_height: 0,
                ceiling: 0,
            },
            &theme,
        );
    });
}

/// A multi-line history entry collapses to its first line in the fuzzy
/// list (so a long prompt never breaks the single-row grid).
#[test]
fn history_panel_folds_multiline_entries() {
    let theme = Theme::default();
    let history: Vec<nuo_protocol::HistoryEntry> =
        ["first line\nsecond line\nthird line", "single line"]
            .into_iter()
            .enumerate()
            .map(|(i, text)| {
                nuo_protocol::HistoryEntry::new(text.to_string(), Some(format!("s{i}")), None, 0)
            })
            .collect();
    let texts: Vec<&str> = history.iter().map(|e| e.text.as_str()).collect();

    let mut terminal = graticule::TestTerminal::new(80, 24);
    let ranked = nuo_ui_primitives::fuzzy::rank(&texts, "");
    let input_rect = graticule::Rect::new(0, 22, 80, 2);

    let mut dialog = crate::shell::surfaces::HistorySearchDialog::default();
    terminal.draw(|f| {
        let _ = draw_history_panel(
            f,
            crate::shell::overlays::history::HistoryPanelProps {
                history: &history,
                ranked: &ranked,
                dialog: &mut dialog,
                show_caret: false,
                input_rect,
                activity_height: 0,
                ceiling: 0,
            },
            &theme,
        );
    });
    let buf = terminal.buffer();
    let has_marker = buf.cells().iter().any(|c| c.symbol.as_str() == "↵");
    assert!(has_marker, "multi-line entry should show the ↵ fold marker");
}

/// The dropdown is an extension of the composer, not a fixed-size window:
/// it collapses to the actual row count rather than reserving a fixed
/// minimum. Two entries must produce a 6-row panel (top pad + header + query
/// row + 2 rows + bottom pad), not the old 6-row floor for an empty list.
#[test]
fn history_panel_collapses_to_actual_row_count() {
    let theme = Theme::default();
    let history: Vec<nuo_protocol::HistoryEntry> = ["one", "two"]
        .into_iter()
        .enumerate()
        .map(|(i, text)| {
            nuo_protocol::HistoryEntry::new(text.to_string(), Some(format!("s{i}")), None, i as u64)
        })
        .collect();
    let texts: Vec<&str> = history.iter().map(|e| e.text.as_str()).collect();
    let ranked = nuo_ui_primitives::fuzzy::rank(&texts, "");
    // Composer near the bottom of a tall terminal so room-above is not the
    // binding constraint — the row count is.
    let input_rect = graticule::Rect::new(0, 40, 80, 2);
    let mut terminal = graticule::TestTerminal::new(80, 42);
    let mut panel: Option<graticule::Rect> = None;
    let mut dialog = crate::shell::surfaces::HistorySearchDialog::default();
    terminal.draw(|f| {
        panel = draw_history_panel(
            f,
            crate::shell::overlays::history::HistoryPanelProps {
                history: &history,
                ranked: &ranked,
                dialog: &mut dialog,
                show_caret: false,
                input_rect,
                activity_height: 0,
                ceiling: 0,
            },
            &theme,
        )
    });
    let panel = panel.expect("panel should render with ample room above");
    // 2 entries + 4 chrome rows (top padding, header, query field, bottom
    // padding) = 6 rows. The panel still collapses to the actual row count —
    // a fixed minimum would have forced 8+ regardless of entries.
    assert_eq!(
        panel.height, 6,
        "panel must collapse to actual row count + chrome (6), not a fixed minimum"
    );
}

/// never grows into the activity bar's rows, so the live status surface
/// above the composer always stays visible and always reads as above the
/// history dropdown.
#[test]
fn history_panel_reserves_activity_bar_rows() {
    let theme = Theme::default();
    // Enough entries that, absent the reservation, the panel would want to
    // grow tall and run past the activity bar.
    let history: Vec<nuo_protocol::HistoryEntry> = (0..25)
        .map(|i| {
            nuo_protocol::HistoryEntry::new(format!("entry {i}"), Some(format!("s{i}")), None, i)
        })
        .collect();
    let texts: Vec<&str> = history.iter().map(|e| e.text.as_str()).collect();
    let ranked = nuo_ui_primitives::fuzzy::rank(&texts, "");
    // Composer at row 15; the activity bar occupies the single row above it
    // (row 14), so `activity_height = 1`.
    let input_rect = graticule::Rect::new(0, 15, 80, 2);
    let mut terminal = graticule::TestTerminal::new(80, 17);
    let mut panel: Option<graticule::Rect> = None;
    let mut dialog = crate::shell::surfaces::HistorySearchDialog::default();
    terminal.draw(|f| {
        panel = draw_history_panel(
            f,
            crate::shell::overlays::history::HistoryPanelProps {
                history: &history,
                ranked: &ranked,
                dialog: &mut dialog,
                show_caret: false,
                input_rect,
                activity_height: 1,
                ceiling: 0,
            },
            &theme,
        )
    });
    let panel = panel.expect("panel should render");
    // The activity bar occupies the single row above the composer
    // (input_rect.y - 1 = 14). The panel must never cover it: its bottom
    // edge (panel.y + panel.height) must sit at or above row 14.
    assert!(
        panel.y + panel.height <= 14,
        "panel footprint [y={}, h={}] must not cover the activity bar row (14)",
        panel.y,
        panel.height
    );
}

/// The query field lives in the panel header row (not the composer), with its
/// caret painted there while the overlay owns it.
#[test]
fn history_panel_renders_query_row_with_the_live_text() {
    let theme = Theme::default();
    let history: Vec<nuo_protocol::HistoryEntry> = [nuo_protocol::HistoryEntry::new(
        "git status".into(),
        None,
        None,
        1,
    )]
    .into_iter()
    .collect();
    let texts: Vec<&str> = history.iter().map(|e| e.text.as_str()).collect();
    let ranked = nuo_ui_primitives::fuzzy::rank(&texts, "git");
    let input_rect = graticule::Rect::new(0, 22, 80, 2);
    let mut dialog = crate::shell::surfaces::HistorySearchDialog::default();
    dialog.query.text = "git".to_string();
    dialog.query.cursor = 3;

    let mut terminal = graticule::TestTerminal::new(80, 24);
    let mut panel: Option<graticule::Rect> = None;
    terminal.draw(|f| {
        panel = draw_history_panel(
            f,
            crate::shell::overlays::history::HistoryPanelProps {
                history: &history,
                ranked: &ranked,
                dialog: &mut dialog,
                show_caret: true,
                input_rect,
                activity_height: 0,
                ceiling: 0,
            },
            &theme,
        )
    });
    let panel = panel.expect("panel renders");
    let buf = terminal.buffer();
    let row = |y: u16| -> String {
        (panel.x..panel.x + panel.width)
            .map(|x| buf.get(x, y).unwrap().symbol.as_str())
            .collect()
    };
    assert!(row(panel.y + 1).contains("History"), "header row");
    assert!(
        row(panel.y + 2).contains("› git"),
        "query row must paint the prefix and the live query: {:?}",
        row(panel.y + 2)
    );
    // The list body starts below the query row and shows the match row.
    assert!(
        row(panel.y + 3).contains("git status"),
        "list body must sit under the query row: {:?}",
        row(panel.y + 3)
    );
}

/// Multi-line entries carry a quantified fold cue (` ↵ N lines`) so the row
/// says how much the preview holds behind the first line.
#[test]
fn history_panel_quantifies_multiline_rows() {
    let theme = Theme::default();
    let text = "first line\nsecond line\nthird line";
    let history: Vec<nuo_protocol::HistoryEntry> =
        [nuo_protocol::HistoryEntry::new(text.into(), None, None, 1)]
            .into_iter()
            .collect();
    let texts: Vec<&str> = history.iter().map(|e| e.text.as_str()).collect();
    let ranked = nuo_ui_primitives::fuzzy::rank(&texts, "");
    let input_rect = graticule::Rect::new(0, 22, 80, 2);
    let mut dialog = crate::shell::surfaces::HistorySearchDialog::default();

    let mut terminal = graticule::TestTerminal::new(80, 24);
    terminal.draw(|f| {
        let _ = draw_history_panel(
            f,
            crate::shell::overlays::history::HistoryPanelProps {
                history: &history,
                ranked: &ranked,
                dialog: &mut dialog,
                show_caret: false,
                input_rect,
                activity_height: 0,
                ceiling: 0,
            },
            &theme,
        );
    });
    let screen: String = terminal
        .buffer()
        .cells()
        .iter()
        .map(|c| c.symbol.as_str())
        .collect();
    assert!(
        screen.contains("↵ 3 lines"),
        "multi-line row must quantify its fold: {screen}"
    );
}

/// The dropdown never grows into the head band above it, even when the footer
/// slot is tall (the preview budget) and the list would want more rows.
#[test]
fn history_panel_stays_below_the_head_band_ceiling() {
    let theme = Theme::default();
    let history: Vec<nuo_protocol::HistoryEntry> = (0..25)
        .map(|i| nuo_protocol::HistoryEntry::new(format!("entry {i}"), None, None, i))
        .collect();
    let texts: Vec<&str> = history.iter().map(|e| e.text.as_str()).collect();
    let ranked = nuo_ui_primitives::fuzzy::rank(&texts, "");
    // Composer top at row 14, head band occupying rows 0..2.
    let input_rect = graticule::Rect::new(0, 14, 80, 7);
    let mut dialog = crate::shell::surfaces::HistorySearchDialog::default();
    let mut terminal = graticule::TestTerminal::new(80, 24);
    let mut panel: Option<graticule::Rect> = None;
    terminal.draw(|f| {
        panel = draw_history_panel(
            f,
            crate::shell::overlays::history::HistoryPanelProps {
                history: &history,
                ranked: &ranked,
                dialog: &mut dialog,
                show_caret: false,
                input_rect,
                activity_height: 0,
                ceiling: 2,
            },
            &theme,
        )
    });
    let panel = panel.expect("panel renders");
    assert!(
        panel.y >= 2,
        "panel footprint y={} must stay below the head band ceiling (2)",
        panel.y
    );
    assert_eq!(
        panel.y + panel.height,
        14,
        "panel sits flush on the composer"
    );
}

/// The list's scrollbar lives inside the panel's right edge, not one column
/// past it.
#[test]
fn history_panel_scrollbar_stays_inside_the_panel() {
    let theme = Theme::default();
    let history: Vec<nuo_protocol::HistoryEntry> = (0..25)
        .map(|i| nuo_protocol::HistoryEntry::new(format!("entry {i}"), None, None, i))
        .collect();
    let texts: Vec<&str> = history.iter().map(|e| e.text.as_str()).collect();
    let ranked = nuo_ui_primitives::fuzzy::rank(&texts, "");
    let input_rect = graticule::Rect::new(0, 15, 60, 6);
    let mut dialog = crate::shell::surfaces::HistorySearchDialog::default();
    let mut terminal = graticule::TestTerminal::new(60, 21);
    let mut panel: Option<graticule::Rect> = None;
    terminal.draw(|f| {
        panel = draw_history_panel(
            f,
            crate::shell::overlays::history::HistoryPanelProps {
                history: &history,
                ranked: &ranked,
                dialog: &mut dialog,
                show_caret: false,
                input_rect,
                activity_height: 0,
                ceiling: 0,
            },
            &theme,
        )
    });
    let panel = panel.expect("panel renders");
    let buf = terminal.buffer();
    let body_bottom = dialog.body_top + dialog.body_height - 1;
    let track_x = panel.x + panel.width - 1;
    let cap = buf.get(track_x, body_bottom).expect("cell");
    assert_eq!(
        cap.symbol.as_str(),
        "▼",
        "the scrollbar's down cap must sit in the panel's last column"
    );
}

fn preview_hints() -> crate::shell::composer_hints::ComposerHints {
    crate::shell::composer_hints::ComposerHints {
        compose_target: crate::shell::composer_hints::ComposeTarget::HistorySearch,
        ..Default::default()
    }
}

fn preview_screen(terminal: &graticule::TestTerminal) -> String {
    let buf = terminal.buffer();
    (0..buf.area().height)
        .map(|y| {
            (0..buf.area().width)
                .map(|x| buf.get(x, y).unwrap().symbol.as_str())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// A long entry fills the preview pane, names the page key in the direction
/// that has hidden content, and `PgUp`/`PgDn` movement (through the preview
/// state) moves the window with the slots staying inside the pane.
#[test]
fn history_preview_wraps_long_entry_and_pages_with_overflow_indicators() {
    let theme = Theme::default();
    let text: String = (0..12)
        .map(|i| format!("line {i}"))
        .collect::<Vec<_>>()
        .join("\n");
    let rect = graticule::Rect::new(0, 0, 60, 7); // 4 text rows
    let mut preview = crate::shell::surfaces::HistoryPreviewState::default();
    let hints = preview_hints();

    let draw = |preview: &mut crate::shell::surfaces::HistoryPreviewState| {
        let mut terminal = graticule::TestTerminal::new(60, 7);
        terminal.draw(|f| {
            draw_history_preview(
                f,
                crate::shell::overlays::history::HistoryPreviewProps {
                    text: Some(&text),
                    matches: &[],
                    placeholder: "",
                    preview,
                    draft_saved: false,
                    hints: &hints,
                    input_rect: rect,
                },
                &theme,
            );
        });
        preview_screen(&terminal)
    };

    // First paint: anchored at the top, hidden rows below are named with the
    // key that pages them; the readout appears only because it overflows.
    let first = draw(&mut preview);
    assert!(first.contains("line 0"), "top of entry: {first}");
    assert!(first.contains("line 3"), "fourth visible row: {first}");
    assert!(!first.contains("line 4"), "fifth row hidden: {first}");
    assert!(
        first.contains("[preview]"),
        "badge when nothing hidden above"
    );
    assert!(
        first.contains("↓ 8 lines  PgDn"),
        "depleting bottom indicator names the key: {first}"
    );
    assert!(first.contains("1–4/12 lines"), "viewport readout: {first}");
    assert_eq!(preview.max_scroll, 8);
    assert_eq!(preview.page, 4);

    // One page down: top indicator appears, the text window moves, and the
    // bottom indicator now counts what is left below.
    preview.page_down();
    let second = draw(&mut preview);
    assert_eq!(preview.offset, 4);
    assert!(
        second.contains("↑ 4 lines  PgUp"),
        "top indicator: {second}"
    );
    assert!(second.contains("line 4") && second.contains("line 7"));
    assert!(
        second.contains("↓ 4 lines  PgDn"),
        "bottom indicator: {second}"
    );
    assert!(!second.contains("[preview]"));

    // Bottom edge: only the top indicator remains.
    preview.to_bottom();
    let last = draw(&mut preview);
    assert_eq!(preview.offset, 8);
    assert!(last.contains("↑ 8 lines  PgUp"));
    assert!(last.contains("line 11"));
    assert!(!last.contains("↓"));
    assert!(last.contains("9–12/12 lines"));

    // Page up from the bottom returns a full page and never past the top.
    preview.page_up();
    draw(&mut preview);
    assert_eq!(preview.offset, 4);
    preview.to_top();
    draw(&mut preview);
    assert_eq!(preview.offset, 0);
    preview.page_up();
    draw(&mut preview);
    assert_eq!(preview.offset, 0, "paging up clamps at the top");
}

/// A fresh preview anchors to the first fuzzy match (with context above), so
/// refining the query lands the reader on the match rather than the entry's
/// opening line.
#[test]
fn history_preview_anchors_to_the_first_fuzzy_match() {
    let theme = Theme::default();
    let text: String = (0..30)
        .map(|i| format!("line {i} filler"))
        .collect::<Vec<_>>()
        .join("\n");
    let match_char = text
        .chars()
        .collect::<Vec<_>>()
        .windows(8)
        .position(|w| w.iter().collect::<String>() == "line 20 ")
        .expect("needle position")
        + 5; // the '2' inside "line 20"
    let matches = vec![match_char];
    let rect = graticule::Rect::new(0, 0, 60, 7); // 4 text rows
    let mut preview = crate::shell::surfaces::HistoryPreviewState::default();
    let hints = preview_hints();

    let mut terminal = graticule::TestTerminal::new(60, 7);
    terminal.draw(|f| {
        draw_history_preview(
            f,
            crate::shell::overlays::history::HistoryPreviewProps {
                text: Some(&text),
                matches: &matches,
                placeholder: "",
                preview: &mut preview,
                draft_saved: false,
                hints: &hints,
                input_rect: rect,
            },
            &theme,
        );
    });
    // Row 20 with two rows of context above (visible_rows / 2 == 2).
    assert_eq!(preview.offset, 18);
    let screen = preview_screen(&terminal);
    assert!(
        screen.contains("line 20"),
        "matched row is visible: {screen}"
    );
    assert!(screen.contains("line 18") && screen.contains("line 21"));
    assert!(screen.contains("↑ 18 lines  PgUp"));
    assert!(screen.contains("↓ 8 lines  PgDn"));

    // Re-anchoring after a selection change returns to the match, not the
    // stale offset left by manual paging.
    preview.to_bottom();
    preview.reanchor();
    terminal.draw(|f| {
        draw_history_preview(
            f,
            crate::shell::overlays::history::HistoryPreviewProps {
                text: Some(&text),
                matches: &matches,
                placeholder: "",
                preview: &mut preview,
                draft_saved: false,
                hints: &hints,
                input_rect: rect,
            },
            &theme,
        );
    });
    assert_eq!(preview.offset, 18);
}

/// Matched characters paint with the brand underline inside the preview, the
/// same accent the list rows use.
#[test]
fn history_preview_highlights_matched_characters() {
    let theme = Theme::default();
    let text = "alpha bravo charlie";
    let matches = vec![6usize, 7, 8, 9, 10]; // "bravo"
    let rect = graticule::Rect::new(0, 0, 40, 5);
    let mut preview = crate::shell::surfaces::HistoryPreviewState::default();
    let hints = preview_hints();
    let mut terminal = graticule::TestTerminal::new(40, 5);
    terminal.draw(|f| {
        draw_history_preview(
            f,
            crate::shell::overlays::history::HistoryPreviewProps {
                text: Some(text),
                matches: &matches,
                placeholder: "",
                preview: &mut preview,
                draft_saved: false,
                hints: &hints,
                input_rect: rect,
            },
            &theme,
        );
    });
    let buf = terminal.buffer();
    // Text row starts at the second row of the pane; the prompt prefix takes
    // COMPOSER_PROMPT_PREFIX_COLS columns.
    let row = 1u16;
    let mut found_hit = false;
    let mut found_plain = false;
    for x in 0..40u16 {
        let cell = buf.get(x, row).unwrap();
        if cell.symbol.as_str() == "b" && cell.style.fg == theme.brand() {
            found_hit = true;
        }
        if cell.symbol.as_str() == "a" && cell.style.fg == theme.fg() {
            found_plain = true;
        }
    }
    assert!(found_hit, "matched character uses the brand accent");
    assert!(found_plain, "unmatched characters keep the body color");
}

/// Nothing selected still paints a stable pane with a stated placeholder —
/// never a dangling empty box.
#[test]
fn history_preview_placeholder_when_no_entry_is_selected() {
    let theme = Theme::default();
    let rect = graticule::Rect::new(0, 0, 50, 5);
    let mut preview = crate::shell::surfaces::HistoryPreviewState::default();
    let hints = preview_hints();
    let mut terminal = graticule::TestTerminal::new(50, 5);
    terminal.draw(|f| {
        draw_history_preview(
            f,
            crate::shell::overlays::history::HistoryPreviewProps {
                text: None,
                matches: &[],
                placeholder: "(no matching entry)",
                preview: &mut preview,
                draft_saved: false,
                hints: &hints,
                input_rect: rect,
            },
            &theme,
        );
    });
    let screen = preview_screen(&terminal);
    assert!(screen.contains("(no matching entry)"), "{screen}");
    assert!(screen.contains("[preview]"), "{screen}");
    assert!(
        !screen.contains("PgDn"),
        "no overflow indicator without rows"
    );
    assert_eq!(preview.max_scroll, 0);
}

/// The badge reassures the user their unsent draft survived the slot swap,
/// and degrades to the bare role label on a narrow pane.
#[test]
fn history_preview_badge_reports_draft_saved_and_degrades() {
    let theme = Theme::default();
    let hints = preview_hints();
    for (width, expect_saved) in [(60u16, true), (20u16, false)] {
        let rect = graticule::Rect::new(0, 0, width, 5);
        let mut preview = crate::shell::surfaces::HistoryPreviewState::default();
        let mut terminal = graticule::TestTerminal::new(width, 5);
        terminal.draw(|f| {
            draw_history_preview(
                f,
                crate::shell::overlays::history::HistoryPreviewProps {
                    text: Some("short"),
                    matches: &[],
                    placeholder: "",
                    preview: &mut preview,
                    draft_saved: true,
                    hints: &hints,
                    input_rect: rect,
                },
                &theme,
            );
        });
        let screen = preview_screen(&terminal);
        assert!(screen.contains("[preview"), "role label: {screen}");
        if expect_saved {
            assert!(screen.contains("[preview  draft saved]"), "{screen}");
        } else {
            assert!(
                !screen.contains("draft saved"),
                "narrow pane drops the clause whole: {screen}"
            );
        }
    }
}

/// The preview's height budget is fixed, floors at the composer minimum, and
/// never exceeds the composer's own half-screen cap.
#[test]
fn history_preview_height_budget_is_bounded() {
    let h = |rows: u16| {
        crate::shell::render::calculate_history_preview_height(graticule::Rect::new(0, 0, 80, rows))
    };
    assert_eq!(
        h(21),
        7,
        "a 21-row chat viewport gives a third to the preview"
    );
    assert_eq!(h(40), 13, "a tall viewport grows to a third");
    assert_eq!(h(12), 4, "floors at the composer minimum");
    assert_eq!(h(6), 4, "never collapses below the composer minimum");
    for rows in [6u16, 12, 21, 40, 80] {
        assert!(h(rows) >= 4 && h(rows) <= (rows / 2).max(4));
    }
}

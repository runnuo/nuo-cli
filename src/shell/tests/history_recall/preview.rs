//! History preview behavior: paging, anchoring, wheel routing, and hover.
//!
//! The preview lives in the composer slot while Ctrl+R is open; these tests
//! drive the real event loop and rendered frame so the geometry the paint
//! reports (body rect, viewport budget, pointer targets) is the one the input
//! handlers consume.

use super::*;
use graticule::event::{
    Event, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};

fn screen_text(terminal: &graticule::TestTerminal) -> String {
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

/// Render a frame at 80x24 and commit its hit-test scene, so pointer routing
/// sees the geometry this paint produced.
fn render_and_commit(app: &mut App) -> graticule::TestTerminal {
    let mut terminal = graticule::TestTerminal::new(80, 24);
    terminal.draw(|f| {
        crate::shell::event_loop::render_frame(app, f, "session-a");
    });
    app.viewport.ui.commit();
    terminal
}

fn long_entry(lines: usize) -> String {
    (0..lines)
        .map(|i| format!("line {i} of long prompt"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn key(code: KeyCode, modifiers: KeyModifiers) -> Event {
    Event::Key(KeyEvent::new(code, modifiers))
}

#[tokio::test]
async fn page_keys_scroll_the_preview_without_moving_the_list_selection() {
    let (mut app, _tmp) = app_in_tempdir(&[], &[]);
    app.session.current_session_id = "session-a".to_string();
    app.record_input_history("short entry".to_string(), Vec::new(), Vec::new());
    app.record_input_history(long_entry(30), Vec::new(), Vec::new());
    app.open_dialog(crate::shell::surfaces::DialogKind::HistorySearch);

    let _ = render_and_commit(&mut app);
    {
        let d = app
            .surfaces
            .surfaces
            .dlg::<crate::shell::surfaces::HistorySearchDialog>();
        assert_eq!(d.index, 0, "newest long entry is selected");
        assert_eq!(d.preview.offset, 0, "fresh preview starts at the top");
        assert!(
            d.preview.max_scroll > 0,
            "a 30-line entry must overflow the preview pane"
        );
    }

    // PgDn pages the preview, leaving the list cursor and list scroll alone.
    crate::shell::event_loop::process_event_for_test(
        &mut app,
        &key(KeyCode::PageDown, KeyModifiers::NONE),
        "session-a",
    )
    .await;
    {
        let d = app
            .surfaces
            .surfaces
            .dlg::<crate::shell::surfaces::HistorySearchDialog>();
        assert!(d.preview.offset > 0, "PgDn scrolls the preview");
        assert_eq!(d.index, 0, "PgDn must not move the list selection");
        assert_eq!(d.scroll, 0, "PgDn must not scroll the list");
    }

    // The repainted frame names the page keys in the direction that now has
    // hidden content.
    let terminal = render_and_commit(&mut app);
    let screen = screen_text(&terminal);
    assert!(
        screen.contains("↑ ")
            && screen.contains("PgUp")
            && screen.contains("↓ ")
            && screen.contains("PgDn"),
        "both directions overflow after one page: {screen}"
    );

    // PgUp returns to the top; Ctrl+End / Ctrl+Home jump to the edges.
    crate::shell::event_loop::process_event_for_test(
        &mut app,
        &key(KeyCode::PageUp, KeyModifiers::NONE),
        "session-a",
    )
    .await;
    assert_eq!(
        app.surfaces
            .surfaces
            .dlg::<crate::shell::surfaces::HistorySearchDialog>()
            .preview
            .offset,
        0,
        "PgUp from the first paged window returns to the top"
    );

    let _ = render_and_commit(&mut app);
    crate::shell::event_loop::process_event_for_test(
        &mut app,
        &key(KeyCode::End, KeyModifiers::CONTROL),
        "session-a",
    )
    .await;
    {
        let d = app
            .surfaces
            .surfaces
            .dlg::<crate::shell::surfaces::HistorySearchDialog>();
        assert_eq!(
            d.preview.offset, d.preview.max_scroll,
            "Ctrl+End jumps to the preview's last window"
        );
    }
    crate::shell::event_loop::process_event_for_test(
        &mut app,
        &key(KeyCode::Home, KeyModifiers::CONTROL),
        "session-a",
    )
    .await;
    assert_eq!(
        app.surfaces
            .surfaces
            .dlg::<crate::shell::surfaces::HistorySearchDialog>()
            .preview
            .offset,
        0,
        "Ctrl+Home jumps back to the preview's first row"
    );
}

#[tokio::test]
async fn selection_change_reanchors_the_preview() {
    let (mut app, _tmp) = app_in_tempdir(&[], &[]);
    app.session.current_session_id = "session-a".to_string();
    app.record_input_history("short entry".to_string(), Vec::new(), Vec::new());
    app.record_input_history(long_entry(30), Vec::new(), Vec::new());
    app.open_dialog(crate::shell::surfaces::DialogKind::HistorySearch);
    let _ = render_and_commit(&mut app);

    // Scroll deep into the long entry, then move the selection down.
    crate::shell::event_loop::process_event_for_test(
        &mut app,
        &key(KeyCode::PageDown, KeyModifiers::NONE),
        "session-a",
    )
    .await;
    assert!(
        app.surfaces
            .surfaces
            .dlg::<crate::shell::surfaces::HistorySearchDialog>()
            .preview
            .offset
            > 0
    );

    crate::shell::event_loop::process_event_for_test(
        &mut app,
        &key(KeyCode::Down, KeyModifiers::NONE),
        "session-a",
    )
    .await;
    {
        let d = app
            .surfaces
            .surfaces
            .dlg::<crate::shell::surfaces::HistorySearchDialog>();
        assert_eq!(d.index, 1, "Down selects the short entry");
        assert!(
            d.preview.anchor_pending,
            "a new selection re-anchors the preview on the next paint"
        );
    }
    let _ = render_and_commit(&mut app);
    {
        let d = app
            .surfaces
            .surfaces
            .dlg::<crate::shell::surfaces::HistorySearchDialog>();
        assert_eq!(d.preview.offset, 0, "short entry starts at the top");
        assert_eq!(d.preview.max_scroll, 0, "short entry does not overflow");
    }

    // Walking back to the long entry anchors it at the top again rather than
    // restoring the previous entry's scroll offset.
    crate::shell::event_loop::process_event_for_test(
        &mut app,
        &key(KeyCode::Up, KeyModifiers::NONE),
        "session-a",
    )
    .await;
    let _ = render_and_commit(&mut app);
    assert_eq!(
        app.surfaces
            .surfaces
            .dlg::<crate::shell::surfaces::HistorySearchDialog>()
            .preview
            .offset,
        0
    );
}

#[tokio::test]
async fn typing_query_paints_in_the_panel_and_anchors_preview_on_first_match() {
    let (mut app, _tmp) = app_in_tempdir(&[], &[]);
    app.session.current_session_id = "session-a".to_string();
    let text: String = (0..30)
        .map(|i| {
            if i == 20 {
                "line 20 NEEDLE".to_string()
            } else {
                format!("line {i} filler")
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    app.record_input_history(text, Vec::new(), Vec::new());
    app.record_input_history("unrelated row".to_string(), Vec::new(), Vec::new());
    app.open_dialog(crate::shell::surfaces::DialogKind::HistorySearch);
    let _ = render_and_commit(&mut app);

    for ch in "needle".chars() {
        crate::shell::event_loop::process_event_for_test(
            &mut app,
            &key(KeyCode::Char(ch), KeyModifiers::NONE),
            "session-a",
        )
        .await;
    }
    {
        let d = app
            .surfaces
            .surfaces
            .dlg::<crate::shell::surfaces::HistorySearchDialog>();
        assert_eq!(
            d.query.text, "needle",
            "typing edits the panel's query field"
        );
        assert_eq!(d.query.cursor, "needle".len());
        assert_eq!(d.index, 0, "a changed query resets the selection");
    }
    assert!(
        app.composer.input.is_empty(),
        "the composer draft must never receive the history query (`[INV-INPUT-01]`)"
    );
    assert_eq!(app.history_rows().len(), 1);

    let terminal = render_and_commit(&mut app);
    let screen = screen_text(&terminal);
    assert!(
        screen.contains("› needle"),
        "the query renders in the panel header row: {screen}"
    );
    assert!(
        screen.contains("NEEDLE"),
        "matched entry previewed: {screen}"
    );
    assert!(
        screen.contains("↑ ") && screen.contains("PgUp"),
        "preview anchored away from the top names the page-up key: {screen}"
    );
    let offset = app
        .surfaces
        .surfaces
        .dlg::<crate::shell::surfaces::HistorySearchDialog>()
        .preview
        .offset;
    assert!(
        offset > 0,
        "anchor lands on the matched row's window, got {offset}"
    );
}

#[tokio::test]
async fn wheel_over_preview_scrolls_preview_and_wheel_over_panel_scrolls_list() {
    let (mut app, _tmp) = app_in_tempdir(&[], &[]);
    app.session.current_session_id = "session-a".to_string();
    for i in 0..20 {
        app.record_input_history(format!("entry {i}"), Vec::new(), Vec::new());
    }
    app.record_input_history(long_entry(30), Vec::new(), Vec::new());
    app.open_dialog(crate::shell::surfaces::DialogKind::HistorySearch);
    let _ = render_and_commit(&mut app);

    let preview_rect = app
        .viewport
        .ui
        .bounds(crate::shell::ui::UiKey::Composer)
        .expect("preview slot rect");
    let panel_rect = app
        .viewport
        .ui
        .bounds(crate::shell::ui::UiKey::Overlay(
            crate::shell::surfaces::OverlaySurface::Dialog(
                crate::shell::surfaces::DialogKind::HistorySearch,
            ),
        ))
        .expect("history panel rect");

    // Wheel down over the preview moves the preview only.
    let wheel_over_preview = Event::Mouse(MouseEvent {
        kind: MouseEventKind::ScrollDown,
        column: preview_rect.x + 4,
        row: preview_rect.y + 2,
        modifiers: KeyModifiers::NONE,
    });
    crate::shell::event_loop::process_event_for_test(&mut app, &wheel_over_preview, "session-a")
        .await;
    {
        let d = app
            .surfaces
            .surfaces
            .dlg::<crate::shell::surfaces::HistorySearchDialog>();
        assert!(
            d.preview.offset > 0,
            "wheel over the preview scrolls the preview"
        );
        assert_eq!(
            d.scroll, 0,
            "wheel over the preview must not scroll the list"
        );
    }

    // Wheel down over the list panel moves the list only.
    let wheel_over_list = Event::Mouse(MouseEvent {
        kind: MouseEventKind::ScrollDown,
        column: panel_rect.x + 4,
        row: panel_rect.y + 4,
        modifiers: KeyModifiers::NONE,
    });
    let preview_before = app
        .surfaces
        .surfaces
        .dlg::<crate::shell::surfaces::HistorySearchDialog>()
        .preview
        .offset;
    crate::shell::event_loop::process_event_for_test(&mut app, &wheel_over_list, "session-a").await;
    {
        let d = app
            .surfaces
            .surfaces
            .dlg::<crate::shell::surfaces::HistorySearchDialog>();
        assert_eq!(
            d.preview.offset, preview_before,
            "list wheel leaves preview alone"
        );
        assert!(d.scroll > 0, "wheel over the panel scrolls the list");
        assert!(
            !d.follow,
            "manual list scroll stops following the selection"
        );
    }
}

#[tokio::test]
async fn hovering_a_history_row_selects_it_for_the_preview() {
    let (mut app, _tmp) = app_in_tempdir(&[], &[]);
    app.session.current_session_id = "session-a".to_string();
    app.record_input_history("first entry".to_string(), Vec::new(), Vec::new());
    app.record_input_history("second entry".to_string(), Vec::new(), Vec::new());
    app.record_input_history("third entry".to_string(), Vec::new(), Vec::new());
    app.open_dialog(crate::shell::surfaces::DialogKind::HistorySearch);
    let _ = render_and_commit(&mut app);

    let (body_top, panel_x, panel_w) = {
        let d = app
            .surfaces
            .surfaces
            .dlg::<crate::shell::surfaces::HistorySearchDialog>();
        let rect = app
            .viewport
            .ui
            .bounds(crate::shell::ui::UiKey::Overlay(
                crate::shell::surfaces::OverlaySurface::Dialog(
                    crate::shell::surfaces::DialogKind::HistorySearch,
                ),
            ))
            .expect("panel rect");
        (d.body_top, rect.x, rect.width)
    };
    assert!(
        app.viewport.ui.target(panel_x + 2, body_top + 1).is_some(),
        "the history panel must be the pointer target over its rows"
    );

    let hover = Event::Mouse(MouseEvent {
        kind: MouseEventKind::Moved,
        column: panel_x + 2,
        row: body_top + 1,
        modifiers: KeyModifiers::NONE,
    });
    crate::shell::event_loop::process_event_for_test(&mut app, &hover, "session-a").await;
    {
        let d = app
            .surfaces
            .surfaces
            .dlg::<crate::shell::surfaces::HistorySearchDialog>();
        assert_eq!(d.index, 1, "hovering the second row selects it");
        assert!(d.follow, "hovered row is kept in view");
        assert!(
            d.preview.anchor_pending,
            "the newly hovered entry re-anchors the preview"
        );
        let _ = panel_w;
    }

    // Resting on the same row must not re-anchor again (it would fight the
    // reader's own PgDn scrolling of that entry's preview).
    let _ = render_and_commit(&mut app);
    app.surfaces
        .surfaces
        .dlg_mut::<crate::shell::surfaces::HistorySearchDialog>()
        .preview
        .scroll_lines(1);
    let hover_same = Event::Mouse(MouseEvent {
        kind: MouseEventKind::Moved,
        column: panel_x + 4,
        row: body_top + 1,
        modifiers: KeyModifiers::NONE,
    });
    crate::shell::event_loop::process_event_for_test(&mut app, &hover_same, "session-a").await;
    assert!(
        !app.surfaces
            .surfaces
            .dlg::<crate::shell::surfaces::HistorySearchDialog>()
            .preview
            .anchor_pending,
        "a motion within the same row must not re-anchor the preview"
    );
}

#[tokio::test]
async fn clicking_the_preview_stays_inside_the_surface_and_clicking_a_row_selects_it() {
    let (mut app, _tmp) = app_in_tempdir(&[], &[]);
    // Production default: clicking outside an overlay dismisses it.
    app.surfaces.click_outside_dismiss = true;
    app.session.current_session_id = "session-a".to_string();
    app.record_input_history("first entry".to_string(), Vec::new(), Vec::new());
    app.record_input_history("second entry".to_string(), Vec::new(), Vec::new());
    app.record_input_history("third entry".to_string(), Vec::new(), Vec::new());
    app.open_dialog(crate::shell::surfaces::DialogKind::HistorySearch);
    let _ = render_and_commit(&mut app);

    let preview_rect = app
        .viewport
        .ui
        .bounds(crate::shell::ui::UiKey::Composer)
        .expect("preview slot rect");
    let (body_top, panel_x) = {
        let d = app
            .surfaces
            .surfaces
            .dlg::<crate::shell::surfaces::HistorySearchDialog>();
        let rect = app
            .viewport
            .ui
            .bounds(crate::shell::ui::UiKey::Overlay(
                crate::shell::surfaces::OverlaySurface::Dialog(
                    crate::shell::surfaces::DialogKind::HistorySearch,
                ),
            ))
            .expect("panel rect");
        (d.body_top, rect.x)
    };
    let press = |x: u16, y: u16| {
        Event::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: x,
            row: y,
            modifiers: KeyModifiers::NONE,
        })
    };

    // A press on the preview is inside the history surface: the dialog stays
    // open and the read-only pane changes nothing.
    crate::shell::event_loop::process_event_for_test(
        &mut app,
        &press(preview_rect.x + 4, preview_rect.y + 2),
        "session-a",
    )
    .await;
    assert_eq!(
        app.active_dialog(),
        Some(crate::shell::surfaces::DialogKind::HistorySearch),
        "clicking the preview must not dismiss the history surface"
    );
    assert_eq!(
        app.surfaces
            .surfaces
            .dlg::<crate::shell::surfaces::HistorySearchDialog>()
            .index,
        0
    );

    // A press on the second list row addresses the painted body rect and
    // selects that row, re-anchoring the preview to it.
    crate::shell::event_loop::process_event_for_test(
        &mut app,
        &press(panel_x + 2, body_top + 1),
        "session-a",
    )
    .await;
    let d = app
        .surfaces
        .surfaces
        .dlg::<crate::shell::surfaces::HistorySearchDialog>();
    assert_eq!(d.index, 1, "click on the painted row selects it");
    assert!(
        d.preview.anchor_pending,
        "clicked row re-anchors the preview"
    );
}

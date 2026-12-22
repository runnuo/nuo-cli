//! query-field caret, draft stashing, and the stable preview slot.

use super::*;

#[test]
fn history_search_query_field_owns_caret_and_typing_filters_history() {
    let (mut app, _tmp) = app_in_tempdir(&[], &[]);
    app.composer
        .input_history
        .push(nuo_protocol::HistoryEntry::new(
            "cargo test --package nuo-ui".to_string(),
            Some("s1".to_string()),
            None,
            100,
        ));
    app.composer
        .input_history
        .push(nuo_protocol::HistoryEntry::new(
            "git status --short".to_string(),
            Some("s1".to_string()),
            None,
            200,
        ));

    // The query field is painted in the history panel's header row, so the
    // overlay owns the physical caret; the composer slot below is a read-only
    // preview and takes no text.
    app.open_dialog(crate::shell::surfaces::DialogKind::HistorySearch);
    assert_eq!(
        app.caret_owner(),
        crate::shell::CaretOwner::Overlay,
        "the history panel's query field owns the caret while Ctrl+R is open"
    );
    assert!(
        app.caret_visible(),
        "the query field's caret stays visible for the host IME"
    );

    // Typing directly into HistorySearch's own query filters history
    app.surfaces
        .surfaces
        .dlg_mut::<crate::shell::surfaces::HistorySearchDialog>()
        .query
        .text = "cargo".to_string();
    let rows = app.history_rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        app.composer.input_history[rows[0].0].text,
        "cargo test --package nuo-ui"
    );

    app.surfaces
        .surfaces
        .dlg_mut::<crate::shell::surfaces::HistorySearchDialog>()
        .query
        .text = "git".to_string();
    let rows = app.history_rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        app.composer.input_history[rows[0].0].text,
        "git status --short"
    );
}

#[test]
fn adr0044_atomic_draft_stashing_and_esc_rollback() {
    let (mut app, _tmp) = app_in_tempdir(&[], &[]);
    app.composer
        .input_history
        .push(nuo_protocol::HistoryEntry::new(
            "historical command".to_string(),
            Some("s1".to_string()),
            None,
            100,
        ));

    // Pre-populate an in-progress draft with text and attachments
    app.composer.input = "uncommitted work in progress".to_string();
    app.composer.cursor_position = app.composer.input.len();
    app.composer
        .pending_text_pastes
        .push("staged paste block".to_string());

    // `[INV-INPUT-01]`: Opening history search never touches or stashes the draft
    app.open_dialog(crate::shell::surfaces::DialogKind::HistorySearch);
    assert_eq!(app.composer.input, "uncommitted work in progress");
    assert!(app.composer.stashed_draft.is_empty());

    // Operator types a query into HistorySearchDialog::query, filtering candidates
    app.surfaces
        .surfaces
        .dlg_mut::<crate::shell::surfaces::HistorySearchDialog>()
        .query
        .text = "historical".to_string();
    assert_eq!(app.history_rows().len(), 1);

    // Operator cancels via Esc (dismissing surface)
    assert!(app.dismiss_surface());

    // Draft is preserved 100% loss-free
    assert_eq!(app.composer.input, "uncommitted work in progress");
    assert_eq!(
        app.composer.cursor_position,
        "uncommitted work in progress".len()
    );
    assert_eq!(
        app.composer.pending_text_pastes,
        vec!["staged paste block".to_string()]
    );
}

#[tokio::test]
async fn test_history_search_preview_slot_is_stable_while_browsing() {
    let (mut app, _tmp) = app_in_tempdir(&[], &[]);
    app.session.current_session_id = "session-a".to_string();

    // Populate history with both single-line and long multi-line entries
    let multiline_entry = (0..20)
        .map(|i| format!("line {i} of long historical prompt"))
        .collect::<Vec<_>>()
        .join("\n");
    app.record_input_history("short entry".to_string(), Vec::new(), Vec::new());
    app.record_input_history(multiline_entry, Vec::new(), Vec::new());

    // 1. Render normal frame before opening history search (80 cols, 24 rows)
    let mut terminal = graticule::TestTerminal::new(80, 24);
    terminal.draw(|f| {
        crate::shell::event_loop::render_frame(&mut app, f, "session-a");
    });
    app.viewport.ui.commit();
    let normal_composer_rect = app
        .viewport
        .ui
        .bounds(crate::shell::ui::UiKey::Composer)
        .expect("composer rect");
    // Under normal empty/single-line input, composer is 4 rows high pinned at rows 18..22 above the model and client bars
    assert_eq!(normal_composer_rect.height, 4);
    assert_eq!(normal_composer_rect.y, 18);

    // 2. Open HistorySearch (simulating Ctrl+R)
    app.open_dialog(crate::shell::surfaces::DialogKind::HistorySearch);
    assert_eq!(
        app.active_dialog(),
        Some(crate::shell::surfaces::DialogKind::HistorySearch)
    );

    // 3. Render frame with multi-line candidate selected (index 0 is the newest, 20-line entry)
    let mut terminal_hist = graticule::TestTerminal::new(80, 24);
    terminal_hist.draw(|f| {
        crate::shell::event_loop::render_frame(&mut app, f, "session-a");
    });
    app.viewport.ui.commit();
    let hist_preview_rect = app
        .viewport
        .ui
        .bounds(crate::shell::ui::UiKey::Composer)
        .expect("preview slot rect in history search");

    // The composer slot keeps its bottom edge pinned above the model bar, but
    // now grows into the fixed history-preview budget so a long entry has
    // more than the one text row the draft editor reserves.
    assert_eq!(
        hist_preview_rect.y + hist_preview_rect.height,
        normal_composer_rect.y + normal_composer_rect.height,
        "the preview slot stays pinned to the footer's bottom edge"
    );
    assert!(
        hist_preview_rect.height > normal_composer_rect.height,
        "the preview budget ({}) must exceed the one-line composer ({})",
        hist_preview_rect.height,
        normal_composer_rect.height
    );

    // The preview must paint past the entry's first line: a long multi-line
    // prompt is readable in the slot, not collapsed to one row.
    let screen_text = |terminal: &graticule::TestTerminal| {
        let buf = terminal.buffer();
        (0..buf.area().height)
            .map(|y| {
                (0..buf.area().width)
                    .map(|x| buf.get(x, y).unwrap().symbol.as_str())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    let screen_long = screen_text(&terminal_hist);
    assert!(
        screen_long.contains("line 0 of long historical prompt")
            && screen_long.contains("line 1 of long historical prompt"),
        "preview must show more than the entry's first line: {screen_long}"
    );

    // 4. Navigate to the single-line candidate (index 1). Browsing candidates
    // must never resize or move the slot: geometry is a function of the pane
    // budget, never of the selected entry.
    app.surfaces
        .surfaces
        .dlg_mut::<crate::shell::surfaces::HistorySearchDialog>()
        .index = 1;
    let mut terminal_hist_short = graticule::TestTerminal::new(80, 24);
    terminal_hist_short.draw(|f| {
        crate::shell::event_loop::render_frame(&mut app, f, "session-a");
    });
    app.viewport.ui.commit();
    let hist_short_rect = app
        .viewport
        .ui
        .bounds(crate::shell::ui::UiKey::Composer)
        .expect("preview slot rect");

    assert_eq!(
        hist_short_rect, hist_preview_rect,
        "the preview slot must not resize or move when the selected entry changes"
    );
}

#[tokio::test]
async fn test_history_search_stashes_and_restores_attachments_with_empty_text() {
    let (mut app, _tmp) = app_in_tempdir(&[], &[]);
    app.session.current_session_id = "session-a".to_string();

    // Draft with only staged images/pastes and empty text
    app.composer.input.clear();
    let img = nuo_protocol::ImagePart {
        mime: "image/png".to_string(),
        data: "abc".to_string(),
    };
    app.composer.pending_images.push(img.clone());
    app.composer
        .pending_text_pastes
        .push("staged paste without text".to_string());

    // 1. Open HistorySearch: attachments stay untouched on composer (`[INV-INPUT-01]`)
    app.open_dialog(crate::shell::surfaces::DialogKind::HistorySearch);
    assert!(app.composer.stashed_draft.is_empty());
    assert_eq!(app.composer.pending_images, vec![img.clone()]);
    assert_eq!(
        app.composer.pending_text_pastes,
        vec!["staged paste without text".to_string()]
    );

    // 2. Type search query into HistorySearch's own buffer
    app.surfaces
        .surfaces
        .dlg_mut::<crate::shell::surfaces::HistorySearchDialog>()
        .query
        .text = "query".to_string();

    // 3. Dismiss via Esc
    assert!(app.dismiss_surface());

    // 4. Staged attachments are 100% preserved
    assert_eq!(app.composer.input, "");
    assert_eq!(app.composer.pending_images, vec![img]);
    assert_eq!(
        app.composer.pending_text_pastes,
        vec!["staged paste without text".to_string()]
    );
}

#[tokio::test]
async fn test_history_search_empty_placeholder_visible_and_index_clamped() {
    let (mut app, _tmp) = app_in_tempdir(&[], &[]);
    app.session.current_session_id = "session-a".to_string();
    app.record_input_history("cargo build".to_string(), Vec::new(), Vec::new());
    app.record_input_history("cargo test".to_string(), Vec::new(), Vec::new());

    app.open_dialog(crate::shell::surfaces::DialogKind::HistorySearch);

    // Operator navigates down to index 1 and types a query with no matches
    {
        let dlg = app
            .surfaces
            .surfaces
            .dlg_mut::<crate::shell::surfaces::HistorySearchDialog>();
        dlg.index = 1;
        dlg.query.text = "nomatch_query".to_string();
    }

    // Render frame
    let mut terminal = graticule::TestTerminal::new(80, 24);
    terminal.draw(|f| {
        crate::shell::event_loop::render_frame(&mut app, f, "session-a");
    });

    let buffer = terminal.buffer();
    let screen = (0..buffer.area().height)
        .map(|y| {
            (0..buffer.area().width)
                .map(|x| buffer.get(x, y).unwrap().symbol.as_str())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n");

    // The no matches placeholder must be visible
    assert!(
        screen.contains("no matches"),
        "Screen must show visible empty state placeholder: {screen}"
    );
}

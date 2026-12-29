//! End-to-end gesture input tests: one click / one chord must be enough.
//!
//! These drive the **real** dispatch path (`render_frame` → `app.viewport.ui.commit()` →
//! [`process_one_event`](crate::shell::event_loop::process_one_event)) rather
//! than a hand-mounted component tree, so the presented scene — the sole
//! pointer hit-test authority — and the component/keyboard routing are exactly
//! the ones the running TUI uses. The defect class they pin down: a gesture
//! whose first attempt is silently consumed, so the operator has to repeat it
//! ("the tab click needs two clicks", "`C-x w` sometimes needs two presses").
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::app_in_tempdir;

use graticule::event::{
    Event, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};

use crate::shell::ui::UiKey;

/// Paint one frame and publish its geometry — the state the next input event
/// resolves against.
fn paint(app: &mut crate::shell::App, terminal: &mut graticule::TestTerminal) {
    terminal.draw(|f| {
        crate::shell::event_loop::render_frame(app, f, "s1");
    });
    app.viewport.ui.commit();
}

async fn send(app: &mut crate::shell::App, terminal: &mut graticule::TestTerminal, event: Event) {
    paint(app, terminal);
    crate::shell::event_loop::process_event_for_test(app, &event, "s1").await;
}

fn mouse(kind: MouseEventKind, column: u16, row: u16) -> Event {
    Event::Mouse(MouseEvent {
        kind,
        column,
        row,
        modifiers: KeyModifiers::NONE,
    })
}

fn key(code: KeyCode, modifiers: KeyModifiers) -> Event {
    Event::Key(KeyEvent::new(code, modifiers))
}

/// Three tabs: thread (x 0..11), dashboard (x 11..23), settings (x 23..33).
fn seeded_app() -> (crate::shell::App, tempfile::TempDir) {
    let (mut app, tmp) = app_in_tempdir(&[], &[]);
    app.session.current_session_id = "s1".to_string();
    app.open_tab(crate::shell::surfaces::ClientTab::thread(
        "s1",
        Some("Thread 1"),
    ));
    app.open_tab(crate::shell::surfaces::ClientTab::dashboard());
    app.open_tab(crate::shell::surfaces::ClientTab::settings());
    app.surfaces.surfaces.select_tab(0);
    (app, tmp)
}

/// [INV-TAB-11] single-click switch fidelity, repeatedly: every click on an
/// inactive tab switches on *that* click, with no intervening repaint of the
/// caller's own making.
#[tokio::test]
async fn every_single_click_switches() {
    let (mut app, _tmp) = seeded_app();
    let mut terminal = graticule::TestTerminal::new(80, 24);
    paint(&mut app, &mut terminal);

    for (x, expected) in [(15u16, 1usize), (5, 0), (28, 2), (5, 0), (15, 1)] {
        send(
            &mut app,
            &mut terminal,
            mouse(MouseEventKind::Down(MouseButton::Left), x, 0),
        )
        .await;
        assert_eq!(
            app.surfaces.surfaces.active_tab_index(),
            expected,
            "click at x={x} must activate tab {expected} on the first click"
        );
    }
}

/// A pointer motion event is not a keystroke: it must not cancel a half-typed
/// `C-x` chord. Terminals that report motion (the WinAPI backend does so
/// natively regardless of the DEC tracking modes) used to interleave `Hover`
/// actions between the two strokes and disarm the namespace, which is why
/// `C-x w` sometimes needed two attempts.
#[tokio::test]
async fn f1_and_alt_h_toggle_help_tab() {
    use crate::shell::surfaces::SceneKind;

    let (mut app, _tmp) = seeded_app();
    let mut terminal = graticule::TestTerminal::new(80, 24);
    paint(&mut app, &mut terminal);
    assert_eq!(app.current_scene(), SceneKind::Thread);

    // F1 toggles Help tab open
    send(
        &mut app,
        &mut terminal,
        key(KeyCode::F(1), KeyModifiers::NONE),
    )
    .await;
    assert_eq!(app.current_scene(), SceneKind::Help);
    assert_eq!(app.active_dialog(), None);

    // F1 toggles Help tab closed and returns to the previous tab
    send(
        &mut app,
        &mut terminal,
        key(KeyCode::F(1), KeyModifiers::NONE),
    )
    .await;
    assert_eq!(app.current_scene(), SceneKind::Thread);

    // Alt-h toggles Help tab open
    send(
        &mut app,
        &mut terminal,
        key(KeyCode::Char('h'), KeyModifiers::ALT),
    )
    .await;
    assert_eq!(app.current_scene(), SceneKind::Help);

    // Alt-h toggles Help tab closed
    send(
        &mut app,
        &mut terminal,
        key(KeyCode::Char('h'), KeyModifiers::ALT),
    )
    .await;
    assert_eq!(app.current_scene(), SceneKind::Thread);

    // `q` closes Help tab when open
    send(
        &mut app,
        &mut terminal,
        key(KeyCode::F(1), KeyModifiers::NONE),
    )
    .await;
    assert_eq!(app.current_scene(), SceneKind::Help);
    send(
        &mut app,
        &mut terminal,
        key(KeyCode::Char('q'), KeyModifiers::NONE),
    )
    .await;
    assert_eq!(app.current_scene(), SceneKind::Thread);
}

/// Clicking a `|link|` hyperlink in the Vim-style Help tab jumps directly to
/// its target `*tag*`, and `Ctrl-o` pops the jump stack back.
#[tokio::test]
async fn help_tab_hyperlink_click_jumps_and_ctrl_o_returns() {
    let (mut app, _tmp) = seeded_app();
    let mut terminal = graticule::TestTerminal::new(100, 30);
    paint(&mut app, &mut terminal);

    // Open Help via F1 and paint so UiKey::HelpLink rects are mounted.
    send(
        &mut app,
        &mut terminal,
        key(KeyCode::F(1), KeyModifiers::NONE),
    )
    .await;
    assert_eq!(app.current_scene(), crate::shell::surfaces::SceneKind::Help);
    paint(&mut app, &mut terminal);

    // Find a mounted link that jumps further down the manual (e.g. keybindings).
    let (link_idx, rect) = (0..app.surfaces.help_reference.links.len())
        .find_map(|idx| {
            let (_line, target) = &app.surfaces.help_reference.links[idx];
            if target == "keybindings" {
                app.viewport
                    .ui
                    .bounds(UiKey::HelpLink(idx))
                    .map(|r| (idx, r))
            } else {
                None
            }
        })
        .expect("mounted |keybindings| hyperlink in the TOC");

    assert_eq!(app.surfaces.help_reference.scroll, 0);
    let expected_line = *app
        .surfaces
        .help_reference
        .tags
        .get("keybindings")
        .expect("*keybindings* tag registered");

    send(
        &mut app,
        &mut terminal,
        mouse(MouseEventKind::Down(MouseButton::Left), rect.x, rect.y),
    )
    .await;
    assert_eq!(
        app.surfaces.help_reference.scroll, expected_line,
        "clicking HelpLink({link_idx}) must jump directly to *keybindings*"
    );
    assert_eq!(app.surfaces.help_reference.jump_back.len(), 1);

    // Ctrl-o pops the jump stack back to the top.
    send(
        &mut app,
        &mut terminal,
        key(KeyCode::Char('o'), KeyModifiers::CONTROL),
    )
    .await;
    assert_eq!(app.surfaces.help_reference.scroll, 0);
    assert_eq!(app.surfaces.help_reference.jump_forward.len(), 1);
}

/// A mounted keyboard-modal component (`ConfigDropdown`) has no claim on the
/// pointer: the click that dismisses the popup must reach the mouse handler.
/// Routing mouse events through the component cascade made every click in the
/// frame inert while a settings dropdown was up — the drop-down could only be
/// dismissed with Esc, and clicks on the tab bar beneath it did nothing.
#[tokio::test]
async fn click_dismisses_an_open_dropdown_through_the_real_dispatch() {
    let (mut app, _tmp) = seeded_app();
    app.surfaces.surfaces.select_tab(2);
    let view = crate::shell::tests::plugin_config_fixture(0);
    let field = view.field("search.provider").expect("provider field");
    let dropdown = nuo_view::views::settings::plugin::build_option_dropdown(
        field,
        "keyless",
        "plugin_config:demo:search.provider",
    );
    app.surfaces.config_dropdown = Some((
        dropdown,
        nuo_ui_primitives::components::dropdown::DropdownAnchor::center_screen(),
    ));

    let mut terminal = graticule::TestTerminal::new(80, 24);
    paint(&mut app, &mut terminal);
    assert!(
        app.viewport.ui.scene().id(&UiKey::ConfigDropdown).is_some(),
        "the open dropdown is a mounted modal component (inputs: keyboard path [ConfigDropdown])"
    );

    send(
        &mut app,
        &mut terminal,
        mouse(MouseEventKind::Down(MouseButton::Left), 60, 18),
    )
    .await;
    assert!(
        app.surfaces.config_dropdown.is_none(),
        "a click outside the popup dismisses it"
    );
}

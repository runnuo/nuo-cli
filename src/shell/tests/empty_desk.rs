//! The empty desk: what the client is when it holds no tab.
//!
//! The router tests pin the structural half (which scene, which tab, which
//! container). These pin the App half — the answers that used to be derived
//! from "are there tabs?" and now come from the scene capability: no composer,
//! no caret, no thread subject, and a fleet summary read from the monitor
//! projection instead of from tab pills that no longer exist.

use super::*;
use crate::shell::event_loop::UiRuntime;
use crate::shell::event_loop::render::{project_hero_subject, project_home_activity};
use crate::shell::event_loop::sync::sync_request_surfaces;
use crate::shell::input::InputAction;
use crate::shell::surfaces::{ClientTab, SceneKind};
use nuo_view::landing::HeroSubject;

/// Close every tab the app holds, landing on the desk through the production
/// transition (a real close, not a bare scene assignment).
fn empty_the_desk(app: &mut App) {
    if app.surfaces.surfaces.tabs().is_empty() {
        // The harness stands on a faked ambient thread with no tab; give it the
        // tab it would have before emptying the strip.
        app.open_tab(ClientTab::thread("t-desk", Some("Desk")));
    }
    while !app.surfaces.surfaces.tabs().is_empty() {
        let _ = app.close_tab(0);
    }
    assert_eq!(app.current_scene(), SceneKind::Home);
}

#[tokio::test]
async fn closing_the_last_view_lands_on_the_desk_not_on_an_exit() {
    let (mut app, _tmp) = app_in_tempdir(&[], &[]);
    app.open_tab(ClientTab::thread("t-a", Some("A")));
    let runtime = UiRuntime::minimal_for_test();
    let flow = crate::shell::event_loop::actions::dispatch_action_for_test(
        &mut app,
        &runtime,
        InputAction::CloseTab,
        "t-a",
    )
    .await;

    // `[INV-HOME-02]`: closing a view is not leaving the client.
    assert_eq!(
        flow,
        crate::shell::event_loop::actions::ActionFlow::Handled,
        "the last tab close must not return `Exit`"
    );
    assert!(app.surfaces.surfaces.tabs().is_empty());
    assert_eq!(app.current_scene(), SceneKind::Home);
}

/// `[INV-HOME-03]`: the desk has no composer, so it has no caret, no focused
/// composer line, and no typing. All three are answers of the same scene
/// capability — stated here because they are three different consumers.
#[test]
fn the_desk_owns_no_caret_and_takes_no_typing() {
    let (mut app, _tmp) = app_in_tempdir(&[], &[]);
    empty_the_desk(&mut app);

    assert_eq!(
        app.caret_owner(),
        crate::shell::CaretOwner::None,
        "no composer behind the desk to anchor an IME over"
    );
    assert!(!app.caret_visible());
    assert!(!app.is_composer_focused());
    assert!(!app.has_composer_content());

    // The same question the router asks before inserting a character.
    assert!(
        !crate::shell::modal_keys::modal_claims_composer_line(
            None,
            SceneKind::Home,
            &crate::shell::modal_keys::ModalKeys::default(),
        ),
        "printable keys are spent on the desk"
    );
    // And the chat surfaces still claim it, so the check is not vacuous.
    assert!(crate::shell::modal_keys::modal_claims_composer_line(
        None,
        SceneKind::Thread,
        &crate::shell::modal_keys::ModalKeys::default(),
    ));
}

/// `[INV-HOME-03]` / `[INV-ASK-01]`: no thread subject on the desk, so a
/// background thread's request can never take a composer slot that is not
/// there — it keeps waiting on its own tab, exactly as it does behind another
/// thread.
#[test]
fn the_desk_asks_for_no_thread_and_never_takes_a_request_slot() {
    let (mut app, _tmp) = app_in_tempdir(&[], &[]);
    app.session.current_session_id = "t-a".to_string();
    app.human.pending_permissions.push(
        "t-a",
        nuo_protocol::PermissionRequest {
            id: "perm-1".to_string(),
            tool: "bash".to_string(),
            ..Default::default()
        },
    );
    empty_the_desk(&mut app);

    assert_eq!(app.ask_thread(), None, "the desk is not a thread subject");
    let runtime = UiRuntime::minimal_for_test();
    sync_request_surfaces(&mut app, &runtime);
    assert_eq!(
        app.active_sheet(),
        None,
        "a request belonging to a closed view waits for its tab"
    );
    assert!(
        app.human.pending_permissions.count_for("t-a") == 1,
        "and it is not dropped either"
    );

    // Opening that thread's tab presents it again: the request was parked, not
    // lost.
    app.open_tab(ClientTab::thread("t-a", Some("A")));
    app.session.current_session_id = "t-a".to_string();
    app.activate_thread_workspace("t-a");
    sync_request_surfaces(&mut app, &runtime);
    assert_eq!(
        app.active_sheet(),
        Some(crate::shell::sheet::SheetKind::Permission)
    );
}

/// The desk's activity summary is the strip's replacement, and it counts the
/// same three states the strip painted — nothing else. `Idle` and `Interrupted`
/// are not something the operator has to act on.
#[test]
fn the_desk_counts_the_fleet_subset_that_needs_attention() {
    let (mut app, _tmp) = app_in_tempdir(&[], &[]);
    assert!(
        project_home_activity(&app).is_quiet(),
        "the harness reports no fleet"
    );

    app.session.host_sessions = vec![
        monitored("run-1", nuo_protocol::ThreadActivity::Running),
        monitored("run-2", nuo_protocol::ThreadActivity::Running),
        monitored("ask-1", nuo_protocol::ThreadActivity::NeedsApproval),
        monitored("ask-2", nuo_protocol::ThreadActivity::NeedsInput),
        monitored("bad-1", nuo_protocol::ThreadActivity::Failed),
        monitored("idle-1", nuo_protocol::ThreadActivity::Idle),
        monitored("stop-1", nuo_protocol::ThreadActivity::Interrupted),
    ];
    let activity = project_home_activity(&app);
    assert_eq!(activity.running, 2);
    assert_eq!(activity.attention, 2);
    assert_eq!(activity.failed, 1);
    assert!(!activity.is_quiet());
}

/// The carousel advances the subject that is on screen: the desk's page set is
/// not the thread's, so the same wall clock must resolve against the desk's
/// pages while the desk is painted.
#[test]
fn the_carousel_subject_follows_the_scene() {
    let (mut app, _tmp) = app_in_tempdir(&[], &[]);
    assert_eq!(project_hero_subject(&app), HeroSubject::Thread);

    empty_the_desk(&mut app);
    assert_eq!(
        project_hero_subject(&app),
        HeroSubject::Desk(project_home_activity(&app)),
        "the desk rotates the desk's pages"
    );
}

fn monitored(id: &str, status: nuo_protocol::ThreadActivity) -> nuo_protocol::MonitoredThread {
    nuo_protocol::MonitoredThread {
        id: id.to_string(),
        title: Some(id.to_string()),
        overview: id.to_string(),
        created_at: 0,
        updated_at: 0,
        message_count: 1,
        hosting: nuo_protocol::ThreadHosting::Hosted,
        status,
        round: 1,
        turn: None,
        output_tokens: 0,
        elapsed_ms: 0,
        current_tool: None,
        activity: None,
        context_tokens: None,
        note: None,
        project_root: "/tmp/proj".to_string(),
        role: "developer".to_string(),
        parent_id: None,
        origin: nuo_protocol::ThreadOrigin::Trunk,
        digest: None,
    }
}

/// The desk paints through the **real** frame pipeline: the stage composes
/// nothing behind it (no transcript pass, no composer pass), and the strip's
/// pointer targets are mounted so `+` and the help portal stay clickable.
#[test]
fn the_desk_paints_through_the_real_frame_pipeline() {
    let (mut app, _tmp) = app_in_tempdir(&[], &[]);
    empty_the_desk(&mut app);
    // A running thread the desk must report on.
    app.session.host_sessions = vec![monitored("run-1", nuo_protocol::ThreadActivity::Running)];

    let mut terminal = graticule::TestTerminal::new(100, 30);
    terminal.draw(|f| {
        crate::shell::event_loop::render_frame(&mut app, f, "test-session");
    });
    // The loop commits the frame after drawing it; the hit map only answers for
    // a committed tree.
    app.viewport.ui.commit();

    let buffer = terminal.buffer();
    let (w, h) = buffer.size();
    let mut screen = String::new();
    for y in 0..h {
        for x in 0..w {
            screen.push_str(buffer.get(x, y).unwrap().symbol.as_str());
        }
        screen.push('\n');
    }
    assert!(screen.contains("home"), "the desk names itself: {screen}");
    assert!(screen.contains("___"), "the wordmark is painted: {screen}");
    assert!(
        screen.contains("1 running"),
        "the fleet is reported: {screen}"
    );
    assert!(
        screen.contains('+'),
        "creation stays reachable from the desk: {screen}"
    );

    // The strip mounted its pointer targets, and the composer mounted none:
    // there is no composer instance on this page at all.
    assert!(
        app.viewport
            .ui
            .bounds(crate::shell::ui::UiKey::TabBar)
            .is_some()
    );
    assert!(
        app.viewport
            .ui
            .bounds(crate::shell::ui::UiKey::TabBarAdd)
            .is_some(),
        "the strip's creation affordance is a live pointer target"
    );
    assert!(
        app.viewport
            .ui
            .bounds(crate::shell::ui::UiKey::Composer)
            .is_none(),
        "the desk mounts no composer instance"
    );
}

/// The desk has no composer, so the scene-entering ritual must not park the
/// thread's keyboard focus "in the composer" there.
///
/// Regression: the arm that parks focus in the composer plane for reading
/// surfaces (Help, Diff, CommandLog, Subagent) also caught `Home`, so entering
/// the desk asserted a fact about a surface that does not exist — and carried
/// that focus into whichever thread was opened next ( `[INV-HOME-03]`).
#[test]
fn entering_the_desk_does_not_focus_a_composer() {
    let (mut app, _tmp) = app_in_tempdir(&[], &[]);
    app.open_tab(ClientTab::thread("t-a", Some("A")));
    // Start from a transcript that genuinely has the caret, so the assertion is
    // about the desk clearing it rather than about never having had it.
    app.threads.focus.enter_composer();
    assert!(app.is_composer_focused(), "the thread owns the caret");

    empty_the_desk(&mut app);

    assert_eq!(app.current_scene(), SceneKind::Home);
    assert!(
        !app.is_composer_focused(),
        "the desk has no composer line for the caret to live on"
    );
    assert_eq!(app.caret_owner(), crate::shell::CaretOwner::None);
}

/// Closing the last tab is a scene *transition*, not a bare field assignment:
/// a stale transcript selection and an in-flight drag must not survive onto the
/// desk, because neither has a surface there.
#[test]
fn closing_the_last_tab_clears_view_state_it_can_no_longer_show() {
    let (mut app, _tmp) = app_in_tempdir(&[], &[]);
    app.open_tab(ClientTab::thread("t-a", Some("A")));
    app.threads.selection = nuo_view::model::selection::SelectionState::Block {
        message_idx: 3,
        block_idx: 1,
    };
    app.viewport.drag = nuo_view::model::selection::SelectionDrag::default();

    empty_the_desk(&mut app);

    assert_eq!(
        app.threads.selection,
        nuo_view::model::selection::SelectionState::None,
        "a selection with no transcript beneath it is a lie the user cannot see"
    );
}

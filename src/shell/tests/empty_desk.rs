//! Browser-style Blank Tab (`SceneKind::Blank` / `TabKind::Blank`) tests.
//!
//! Verifies the browser New Tab lifecycle:
//! - Closing the last workspace tab opens a fresh Blank Tab (never 0 tabs, never Exit);
//! - `+` / `Alt-t` opens a new Blank Tab;
//! - Choosing Settings / Help / Start conversation replaces the Blank Tab in-place;
//! - Option 1 reuses the last conversation mode and binds the CLI startup workspace
//!   only when that mode requires a workspace;
//! - Blank Tab has no composer/caret/thread subject, reports fleet activity, and
//!   mounts clickable `UiKey::BlankOption(0..4)` targets.

use super::*;
use crate::shell::event_loop::UiRuntime;
use crate::shell::event_loop::render::{project_hero_subject, project_home_activity};
use crate::shell::event_loop::sync::sync_request_surfaces;
use crate::shell::input::InputAction;
use crate::shell::last_conversation::LastConversationMode;
use crate::shell::surfaces::{ClientTab, DialogKind, SceneKind, TabKind};
use nuo_view::landing::HeroSubject;

fn open_single_blank_tab(app: &mut App) {
    while !app.surfaces.surfaces.tabs().is_empty() {
        let _ = app.close_tab(0);
    }
    app.open_blank_tab();
    assert_eq!(app.current_scene(), SceneKind::Blank);
    assert_eq!(app.surfaces.surfaces.tabs().len(), 1);
    assert!(app.surfaces.surfaces.tabs()[0].is_blank());
}

#[tokio::test]
async fn closing_the_last_thread_tab_opens_a_blank_tab_not_an_exit() {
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

    assert_eq!(
        flow,
        crate::shell::event_loop::actions::ActionFlow::Handled,
        "closing the last tab must not exit"
    );
    assert_eq!(
        app.surfaces.surfaces.tabs().len(),
        1,
        "closing the last tab always leaves a Blank Tab"
    );
    assert!(app.surfaces.surfaces.tabs()[0].is_blank());
    assert_eq!(app.current_scene(), SceneKind::Blank);

    // Closing the sole Blank Tab keeps it open cleanly.
    let flow2 = crate::shell::event_loop::actions::dispatch_action_for_test(
        &mut app,
        &runtime,
        InputAction::CloseTab,
        "",
    )
    .await;
    assert_eq!(
        flow2,
        crate::shell::event_loop::actions::ActionFlow::Handled
    );
    assert_eq!(app.surfaces.surfaces.tabs().len(), 1);
    assert!(app.surfaces.surfaces.tabs()[0].is_blank());
}

#[tokio::test]
async fn alt_t_opens_a_new_blank_tab_like_a_browser() {
    let (mut app, _tmp) = app_in_tempdir(&[], &[]);
    app.open_tab(ClientTab::thread("t-a", Some("A")));
    let runtime = UiRuntime::minimal_for_test();

    let flow = crate::shell::event_loop::actions::dispatch_action_for_test(
        &mut app,
        &runtime,
        InputAction::OpenBlankTab,
        "t-a",
    )
    .await;
    assert_eq!(flow, crate::shell::event_loop::actions::ActionFlow::Handled);
    assert_eq!(app.surfaces.surfaces.tabs().len(), 2);
    assert!(app.surfaces.surfaces.active_tab().unwrap().is_blank());
    assert_eq!(app.current_scene(), SceneKind::Blank);
}

#[tokio::test]
async fn choosing_settings_or_help_on_blank_tab_replaces_it_in_place() {
    let (mut app, _tmp) = app_in_tempdir(&[], &[]);
    let runtime = UiRuntime::minimal_for_test();

    open_single_blank_tab(&mut app);
    // Option 3 (index 2): Settings replaces the blank tab in-place.
    let _ = crate::shell::event_loop::actions::dispatch_action_for_test(
        &mut app,
        &runtime,
        InputAction::BlankActivateIndex(2),
        "",
    )
    .await;
    assert_eq!(app.surfaces.surfaces.tabs().len(), 1);
    assert_eq!(app.surfaces.surfaces.tabs()[0].kind, TabKind::Settings);
    assert_eq!(app.current_scene(), SceneKind::Settings);

    // Open a second Blank Tab and choose Help (index 3) -> replaces Blank Tab in-place.
    app.open_blank_tab();
    assert_eq!(app.surfaces.surfaces.tabs().len(), 2);
    let _ = crate::shell::event_loop::actions::dispatch_action_for_test(
        &mut app,
        &runtime,
        InputAction::BlankActivateIndex(3),
        "",
    )
    .await;
    assert_eq!(app.surfaces.surfaces.tabs().len(), 2);
    assert_eq!(app.surfaces.surfaces.tabs()[1].kind, TabKind::Help);
    assert_eq!(app.current_scene(), SceneKind::Help);

    // Open another Blank Tab and choose Settings again -> focuses existing Settings and drops the Blank Tab.
    app.open_blank_tab();
    assert_eq!(app.surfaces.surfaces.tabs().len(), 3);
    let _ = crate::shell::event_loop::actions::dispatch_action_for_test(
        &mut app,
        &runtime,
        InputAction::BlankActivateIndex(2),
        "",
    )
    .await;
    assert_eq!(app.surfaces.surfaces.tabs().len(), 2);
    assert_eq!(app.current_scene(), SceneKind::Settings);
}

#[tokio::test]
async fn blank_tab_option_1_launches_with_last_conversation_mode_and_cli_workspace() {
    let (mut app, _tmp) = app_in_tempdir(&[], &[]);
    let (tx, mut rx) = tokio::sync::mpsc::channel(16);
    app.link.tx = tx;
    let runtime = UiRuntime::minimal_for_test();
    let cli_ws = std::path::PathBuf::from("/tmp/cli-launch-workspace");
    app.session.project_scope = Some(cli_ws.clone());

    // Record a previous workspace-bound custom role with auto-approve.
    app.session.last_conversation.record(LastConversationMode {
        role: Some("ops".to_string()),
        agent_name: Some("Ops".to_string()),
        room: None,
        unattended: true,
        confined: true,
        needs_workspace: true,
    });
    open_single_blank_tab(&mut app);
    let blank_id = app.surfaces.surfaces.active_tab().unwrap().blank_id();

    let _ = crate::shell::event_loop::actions::dispatch_action_for_test(
        &mut app,
        &runtime,
        InputAction::BlankActivateIndex(0),
        "",
    )
    .await;

    assert_eq!(app.session.replace_blank_tab, blank_id);
    let outbound = rx.try_recv().expect("subscribe sent");
    match outbound {
        crate::shell::client::ClientOutbound::Subscribe { target, project } => {
            assert_eq!(project, Some(cli_ws));
            match target {
                nuo_protocol::ThreadTarget::New { options } => {
                    let opts = options.expect("non-default init options");
                    assert_eq!(opts.role.as_deref(), Some("ops"));
                    assert!(opts.unattended);
                    assert!(opts.confined);
                }
                other => panic!("expected ThreadTarget::New, got {other:?}"),
            }
        }
        other => panic!("expected Subscribe, got {other:?}"),
    }

    // Now test an unbound last conversation mode: CLI workspace must NOT be passed.
    app.session.last_conversation.record(LastConversationMode {
        role: Some("philosophist".to_string()),
        agent_name: Some("Philosophist".to_string()),
        room: None,
        unattended: false,
        confined: true,
        needs_workspace: false,
    });
    let _ = crate::shell::event_loop::actions::dispatch_action_for_test(
        &mut app,
        &runtime,
        InputAction::BlankActivateIndex(0),
        "",
    )
    .await;
    let outbound = rx.try_recv().expect("unbound subscribe sent");
    match outbound {
        crate::shell::client::ClientOutbound::Subscribe { target, project } => {
            assert_eq!(project, None, "unbound mode must not bind CLI workspace");
            match target {
                nuo_protocol::ThreadTarget::New { options } => {
                    assert_eq!(
                        options.and_then(|o| o.role).as_deref(),
                        Some("philosophist")
                    );
                }
                other => panic!("expected ThreadTarget::New, got {other:?}"),
            }
        }
        other => panic!("expected Subscribe, got {other:?}"),
    }
}

#[tokio::test]
async fn blank_tab_option_2_opens_threads_picker() {
    let (mut app, _tmp) = app_in_tempdir(&[], &[]);
    let runtime = UiRuntime::minimal_for_test();
    open_single_blank_tab(&mut app);

    let _ = crate::shell::event_loop::actions::dispatch_action_for_test(
        &mut app,
        &runtime,
        InputAction::BlankActivateIndex(1),
        "",
    )
    .await;
    assert_eq!(app.active_dialog(), Some(DialogKind::Threads));
}

#[test]
fn blank_tab_owns_no_caret_and_takes_no_composer_typing() {
    let (mut app, _tmp) = app_in_tempdir(&[], &[]);
    open_single_blank_tab(&mut app);

    assert_eq!(app.caret_owner(), crate::shell::CaretOwner::None);
    assert!(!app.caret_visible());
    assert!(!app.is_composer_focused());
    assert!(!app.has_composer_content());

    assert!(!crate::shell::modal_keys::modal_claims_composer_line(
        None,
        SceneKind::Blank,
        &crate::shell::modal_keys::ModalKeys::default(),
    ));
    assert!(crate::shell::modal_keys::modal_claims_composer_line(
        None,
        SceneKind::Thread,
        &crate::shell::modal_keys::ModalKeys::default(),
    ));
}

#[test]
fn blank_tab_asks_for_no_thread_and_never_takes_a_request_slot() {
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
    open_single_blank_tab(&mut app);

    assert_eq!(app.ask_thread(), None);
    sync_request_surfaces(&mut app);
    assert_eq!(app.active_sheet(), None);
    assert_eq!(app.human.pending_permissions.count_for("t-a"), 1);

    app.open_tab(ClientTab::thread("t-a", Some("A")));
    app.session.current_session_id = "t-a".to_string();
    app.activate_thread_workspace("t-a");
    sync_request_surfaces(&mut app);
    assert_eq!(
        app.active_sheet(),
        Some(crate::shell::sheet::SheetKind::Permission)
    );
}

#[test]
fn blank_tab_counts_fleet_subset_that_needs_attention() {
    let (mut app, _tmp) = app_in_tempdir(&[], &[]);
    assert!(project_home_activity(&app).is_quiet());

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

#[test]
fn hero_subject_follows_the_scene() {
    let (mut app, _tmp) = app_in_tempdir(&[], &[]);
    assert_eq!(project_hero_subject(&app), HeroSubject::Thread);

    open_single_blank_tab(&mut app);
    assert_eq!(
        project_hero_subject(&app),
        HeroSubject::Desk(project_home_activity(&app)),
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
        round_started_at_ms: None,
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

#[test]
fn blank_tab_paints_through_real_frame_pipeline_and_mounts_four_options() {
    let (mut app, _tmp) = app_in_tempdir(&[], &[]);
    open_single_blank_tab(&mut app);
    app.session.host_sessions = vec![monitored("run-1", nuo_protocol::ThreadActivity::Running)];

    let mut terminal = graticule::TestTerminal::new(100, 30);
    terminal.draw(|f| {
        crate::shell::event_loop::render_frame(&mut app, f, "test-session");
    });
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
    assert!(
        screen.contains("new tab"),
        "blank tab pill and head painted: {screen}"
    );
    assert!(screen.contains("___"), "wordmark painted: {screen}");
    assert!(screen.contains("1 running"), "fleet reported: {screen}");
    assert!(screen.contains("Start conversation"), "{screen}");
    assert!(screen.contains("Threads"), "{screen}");
    assert!(screen.contains("Settings"), "{screen}");
    assert!(screen.contains("Help"), "{screen}");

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
            .is_some()
    );
    assert!(
        app.viewport
            .ui
            .bounds(crate::shell::ui::UiKey::Composer)
            .is_none()
    );
    for i in 0..4 {
        assert!(
            app.viewport
                .ui
                .bounds(crate::shell::ui::UiKey::BlankOption(i))
                .is_some(),
            "BlankOption({i}) must be mounted as a clickable target"
        );
    }
}

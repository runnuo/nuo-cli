//! Tab management handlers (activation, close, browser-model Blank Tab, and
//! last-conversation launch).
use super::ActionFlow;
use super::navigation::{enter_panel, enter_scene, open_help_tab};
use crate::shell::App;
use crate::shell::event_loop::runtime::UiRuntime;
use crate::shell::overlays::home_scene::{BLANK_OPTION_COUNT, BlankAction};
use crate::shell::surfaces::{DialogKind, SceneKind, TabKind};
use nuo_view::model::selection::SelectionState;
use std::sync::atomic::Ordering;

pub(crate) fn activate_tab_at_index(
    app: &mut App,
    index: usize,
    runtime: &UiRuntime,
    viewed_session_id: &str,
) -> ActionFlow {
    let current_idx = app.surfaces.surfaces.active_tab_index();
    if index == current_idx {
        // [INV-TAB-11] Idempotent container gesture: Re-selecting the already active tab
        // still repaints to re-synchronise hit-test geometry with live state.
        runtime.dirty.store(true, Ordering::SeqCst);
        runtime.dirty_notify.notify_waiters();
        return ActionFlow::Handled;
    }

    if let Some(target_tab) = app.surfaces.surfaces.tabs().get(index).cloned() {
        app.park_current_thread_draft();

        let was_in_thread = app.current_scene() == SceneKind::Thread;
        app.surfaces.surfaces.select_tab(index);
        match &target_tab.kind {
            TabKind::Thread(id) => {
                if !was_in_thread {
                    enter_scene(app, SceneKind::Thread, runtime);
                }
                if id != viewed_session_id {
                    app.activate_thread_workspace(id);
                } else {
                    app.acknowledge_thread_outcome(id);
                    app.hand_composer_to_current_thread();
                }
                app.threads.selection = SelectionState::None;
            }
            TabKind::Dashboard => {
                enter_scene(app, SceneKind::Dashboard, runtime);
            }
            TabKind::Settings => {
                enter_scene(app, SceneKind::Settings, runtime);
            }
            TabKind::Help => {
                enter_scene(app, SceneKind::Help, runtime);
            }
            TabKind::Blank(_) => {
                app.surfaces.blank_hover = None;
                app.threads.selection = SelectionState::None;
                app.viewport.drag.cancel();
                app.hand_composer_to_current_thread();
            }
        }
    }

    runtime.dirty.store(true, Ordering::SeqCst);
    runtime.dirty_notify.notify_waiters();

    ActionFlow::Handled
}

/// Close the tab at `index` and automatically activate the next tab according to
/// MRU history, or open a fresh Blank Tab if that closed the last tab so the
/// client always holds at least one tab pill (browser New Tab model).
pub(crate) fn handle_close_tab_at(
    app: &mut App,
    index: usize,
    runtime: &UiRuntime,
    viewed_session_id: &str,
) -> ActionFlow {
    let tab_count = app.surfaces.surfaces.tabs().len();
    if index >= tab_count {
        return ActionFlow::Handled;
    }

    // Closing the sole Blank Tab keeps a clean Blank Tab open instead of
    // leaving a tabless strip or exiting (Quit is Ctrl-c).
    if tab_count == 1
        && app
            .surfaces
            .surfaces
            .tabs()
            .first()
            .is_some_and(|t| t.is_blank())
    {
        app.surfaces.blank_selected = 0;
        app.surfaces.blank_hover = None;
        runtime.dirty.store(true, Ordering::SeqCst);
        runtime.dirty_notify.notify_waiters();
        return ActionFlow::Handled;
    }

    let closed_tab = app.close_tab(index);
    if let Some(crate::shell::surfaces::ClientTab {
        kind: TabKind::Thread(closed_id),
        ..
    }) = closed_tab
    {
        app.close_thread_workspace(&closed_id);
    }
    if app.surfaces.surfaces.tabs().is_empty() {
        // Closing the last workspace tab opens a fresh Blank Tab rather than
        // exiting or leaving an empty strip.
        app.open_blank_tab();
        runtime.dirty.store(true, Ordering::SeqCst);
        runtime.dirty_notify.notify_waiters();
        return ActionFlow::Handled;
    }

    if let Some(target_tab) = app.surfaces.surfaces.active_tab().cloned() {
        match &target_tab.kind {
            TabKind::Thread(id) => {
                enter_scene(app, SceneKind::Thread, runtime);
                if id != viewed_session_id {
                    app.activate_thread_workspace(id);
                } else {
                    app.acknowledge_thread_outcome(id);
                    app.hand_composer_to_current_thread();
                }
                app.threads.selection = SelectionState::None;
            }
            TabKind::Dashboard => {
                enter_scene(app, SceneKind::Dashboard, runtime);
            }
            TabKind::Settings => {
                enter_scene(app, SceneKind::Settings, runtime);
            }
            TabKind::Help => {
                enter_scene(app, SceneKind::Help, runtime);
            }
            TabKind::Blank(_) => {
                app.surfaces.blank_hover = None;
                app.threads.selection = SelectionState::None;
                app.viewport.drag.cancel();
                app.hand_composer_to_current_thread();
            }
        }
    }

    runtime.dirty.store(true, Ordering::SeqCst);
    runtime.dirty_notify.notify_waiters();

    ActionFlow::Handled
}

/// Close the active tab (the keyboard and palette path).
pub(crate) fn handle_close_tab(
    app: &mut App,
    runtime: &UiRuntime,
    viewed_session_id: &str,
) -> ActionFlow {
    let active_idx = app.surfaces.surfaces.active_tab_index();
    handle_close_tab_at(app, active_idx, runtime, viewed_session_id)
}

/// Open a fresh browser-style Blank Tab (`+` / `Alt-t` / Palette `New Tab`).
pub(crate) fn handle_open_blank_tab(app: &mut App, runtime: &UiRuntime) -> ActionFlow {
    app.surfaces.startup_overlay = crate::shell::StartupOverlay::None;
    app.dismiss_active_dialog();
    app.open_blank_tab();
    app.threads.selection = SelectionState::None;
    app.viewport.drag.cancel();
    runtime.dirty.store(true, Ordering::SeqCst);
    runtime.dirty_notify.notify_waiters();
    ActionFlow::Handled
}

/// The strip's `+` button: opens a new browser-style Blank Tab.
pub(crate) fn handle_add_tab(
    app: &mut App,
    runtime: &UiRuntime,
    _viewed_session_id: &str,
) -> ActionFlow {
    handle_open_blank_tab(app, runtime)
}

/// Start a fresh thread using the user's last conversation mode (agent/role,
/// multi-agent room, safety posture, and workspace policy: binding to the CLI
/// startup workspace when the mode requires one, or launching unbound when not).
///
/// When triggered from a Blank Tab, marks that Blank Tab to be replaced in-place
/// when `Wire::Subscribed` confirms the new thread.
pub(crate) fn start_conversation_with_last_mode(app: &mut App) {
    app.surfaces.startup_overlay = crate::shell::StartupOverlay::None;
    app.dismiss_active_dialog();

    let mode = app
        .session
        .last_conversation
        .effective(&app.session.initial_init_options);
    let init_options = mode.to_init_options();
    let project = mode.resolve_workspace(app.session.project_scope.as_deref());
    let room_cmd = mode.room_create_command();

    let active_blank_id = app
        .surfaces
        .surfaces
        .active_tab()
        .and_then(|t| t.blank_id());
    app.session.replace_blank_tab = active_blank_id;
    app.session.replace_empty_thread =
        if app.is_current_thread_empty() && !app.session.current_session_id.is_empty() {
            Some(app.session.current_session_id.clone())
        } else {
            None
        };
    app.session.pending_room_create = room_cmd;

    let target = nuo_protocol::ThreadTarget::New {
        options: (!init_options.is_default()).then_some(init_options),
    };
    let sent = app.subscribe_thread(target.clone(), project.clone());
    if !sent {
        if !matches!(
            app.link.phase,
            crate::shell::app::state::ClientLinkPhase::Connected { .. }
        ) {
            // Link is still coming up: queue the subscribe so it fires the
            // instant the server handshake completes.
            app.session.pending_initial_subscribe = Some((target, project));
        } else {
            app.session.replace_empty_thread = None;
            app.session.replace_blank_tab = None;
            app.session.pending_room_create = None;
        }
    }
}

/// Single canonical client entry point for starting a fresh thread directly
/// (e.g. `n` in the Threads picker), reusing the last conversation mode.
pub(crate) fn start_fresh_thread_bare(app: &mut App) {
    start_conversation_with_last_mode(app);
}

/// Move the Blank Tab option cursor up or down (wrapping cleanly across 0..4).
pub(crate) fn move_blank_selection(app: &mut App, forward: bool) {
    let count = BLANK_OPTION_COUNT;
    let cur = app.surfaces.blank_selected.min(count - 1);
    app.surfaces.blank_selected = if forward {
        (cur + 1) % count
    } else if cur == 0 {
        count - 1
    } else {
        cur - 1
    };
}

/// Activate Blank Tab option `index` (`0..4`).
pub(crate) fn activate_blank_option(
    app: &mut App,
    index: usize,
    runtime: &UiRuntime,
    viewed_session_id: &str,
) -> ActionFlow {
    let Some(action) = BlankAction::from_index(index) else {
        return ActionFlow::Handled;
    };
    app.surfaces.blank_selected = index;
    match action {
        BlankAction::StartConversation => {
            start_conversation_with_last_mode(app);
        }
        BlankAction::Threads => {
            enter_panel(app, DialogKind::Threads, runtime, viewed_session_id);
        }
        BlankAction::Settings => {
            enter_scene(app, SceneKind::Settings, runtime);
        }
        BlankAction::Help => {
            open_help_tab(app);
        }
    }
    runtime.dirty.store(true, Ordering::SeqCst);
    runtime.dirty_notify.notify_waiters();
    ActionFlow::Handled
}

//! Surface and scene navigation handlers.
use super::host;
use crate::shell::App;
use crate::shell::event_loop::runtime::UiRuntime;
use crate::shell::event_loop::sync::show_local_toast;
use nuo_protocol::AgentRequest;
use nuo_view::model::selection::SelectionState;

/// Say why `id` was refused when the reason is the layer order rather than a
/// missing context ( `[INV-SURFACE-17]`): the user asked for something
/// visible and must not get silence.
pub(crate) fn explain_refused_dialog(app: &mut App, id: crate::shell::surfaces::DialogKind) {
    if !app.surfaces.surfaces.presents_on_top(id) {
        show_local_toast(
            app,
            format!("Close the open dialog to open {}.", id.label()),
            false,
            std::time::Duration::from_millis(2400),
        );
    }
}

/// Toggle the contextual `F1` card: the one action behind the chord, the
/// palette row, and the client bar help action.
pub(crate) fn toggle_help_card(app: &mut App) {
    use crate::shell::surfaces::DialogKind;
    if app.active_dialog() == Some(DialogKind::Help) {
        app.dismiss_surface();
    } else {
        // `open_dialog` reports a first open, not success: ask the router.
        app.open_dialog(DialogKind::Help);
        if app.active_dialog() != Some(DialogKind::Help) {
            explain_refused_dialog(app, DialogKind::Help);
        }
    }
}

pub(crate) fn enter_panel(
    app: &mut App,
    id: impl Into<crate::shell::surfaces::DialogKind>,
    runtime: &UiRuntime,
    viewed_session_id: &str,
) -> bool {
    use crate::shell::surfaces::DialogKind;

    let id = id.into();
    if !app.dialog_available(id) {
        explain_refused_dialog(app, id);
        return false;
    }
    let first = app.open_dialog(id);
    app.threads.selection = SelectionState::None;
    app.threads.focus.browse();
    app.viewport.drag.cancel();

    if first {
        match id {
            DialogKind::Models => {
                let rows = app.models_flat_filtered();
                let index = rows
                    .iter()
                    .position(|row| {
                        row.provider_id == app.threads.current_provider
                            && row.model == app.threads.current_model
                            && row.usable
                    })
                    .or_else(|| rows.iter().position(|r| r.usable))
                    .unwrap_or(0);
                let m = &mut app
                    .surfaces
                    .surfaces
                    .dlg_mut::<crate::shell::surfaces::ModelsDialog>();
                m.search = false;
                m.follow = true;
                m.index = index;
                app.composer.suggestion_index = None;
            }
            DialogKind::Connections => {
                let ranked = app.providers_filtered();
                let default_id = app.surfaces.provider_picker.default_id.clone();
                let index = ranked
                    .iter()
                    .position(|row| row.id == app.threads.current_provider)
                    .or_else(|| ranked.iter().position(|row| row.id == default_id))
                    .unwrap_or(0);
                let c = &mut app
                    .surfaces
                    .surfaces
                    .dlg_mut::<crate::shell::surfaces::ConnectionsDialog>();
                c.search = false;
                c.follow = true;
                c.index = index;
                app.composer.suggestion_index = None;
            }
            DialogKind::HistorySearch => {
                app.surfaces
                    .surfaces
                    .dlg_mut::<crate::shell::surfaces::HistorySearchDialog>()
                    .index = 0;
                app.surfaces
                    .surfaces
                    .dlg_mut::<crate::shell::surfaces::HistorySearchDialog>()
                    .scroll = 0;
                app.surfaces
                    .surfaces
                    .dlg_mut::<crate::shell::surfaces::HistorySearchDialog>()
                    .follow = true;
            }
            _ => {}
        }
    }

    app.reconcile_queue_editor_hold_for(Some(viewed_session_id));

    let request = match id {
        // [INV-USAGE-01]: the usage report is an installation-wide
        // aggregate, so it is fetched over the session-free control plane rather
        // than this session's duplex. Always re-query: the report is a 400-day
        // historical fold, and the previous numbers stay on screen until the
        // fresh reply lands, so reopening never flashes the loading state.
        DialogKind::UsageStats => {
            host::refresh_usage(app, runtime);
            None
        }
        DialogKind::Quotas => {
            let filter = app
                .telemetry
                .provider_quotas
                .as_ref()
                .and_then(|q| q.provider_filter.clone());
            Some(AgentRequest::QueryProviderQuotas {
                provider: filter,
                force_refresh: false,
            })
        }
        DialogKind::Models => Some(AgentRequest::QueryProviderQuotas {
            provider: None,
            force_refresh: false,
        }),
        DialogKind::Threads => Some(AgentRequest::QueryThreadsOverview),
        // A thread dialog fetches its projection through the one path a
        // restored dialog also takes ( `[INV-SURFACE-12]`).
        _ => app.thread_dialog_refresh(id, viewed_session_id),
    };
    if let Some(request) = request
        && !app.send_intent(request)
    {
        show_local_toast(
            app,
            format!("Could not refresh {}: backend disconnected.", id.label()),
            true,
            std::time::Duration::from_millis(3200),
        );
    }

    let _ = runtime;
    first
}

pub(crate) fn enter_scene(
    app: &mut App,
    scene: impl Into<crate::shell::surfaces::SceneKind>,
    runtime: &UiRuntime,
) {
    use crate::shell::surfaces::SceneKind;

    let scene = scene.into();
    let previous = app.current_scene();
    if previous != scene {
        if previous == SceneKind::Thread {
            app.park_current_thread_draft();
        }
        app.leave_scene_for_navigation(previous);
    }
    match scene {
        SceneKind::Dashboard => {
            app.open_tab(crate::shell::surfaces::ClientTab::dashboard());
        }
        SceneKind::Settings => {
            app.open_tab(crate::shell::surfaces::ClientTab::settings());
        }
        _ => {
            app.switch_scene(scene);
        }
    }
    app.threads.selection = SelectionState::None;
    // Thread focus plane is owned by `ThreadInstance` and must survive
    // leaving to Dashboard/Settings and returning to Thread without clobbering.
    //
    // The empty desk is excluded on purpose: it has no composer for the plane to
    // describe, so parking the thread focus "in the composer" there would state a
    // fact about a surface that does not exist — and carry it into whichever
    // thread is opened next ( `[INV-HOME-03]`).
    if !matches!(
        scene,
        SceneKind::Thread | SceneKind::Dashboard | SceneKind::Settings | SceneKind::Home
    ) {
        app.threads.focus.enter_composer();
    }
    app.viewport.drag.cancel();
    // A scene transition re-homes the composer line: leaving the chat for a
    // workspace parks the thread's draft and releases the buffer, and returning
    // to a thread installs that thread's draft. Unconditional,
    // because the same scene can be re-entered with a different tab — a
    // Dashboard tab closed onto its neighbour — and the hand-off is a no-op when
    // the owner is already correct.
    app.hand_composer_to_current_thread();

    let request = match scene {
        SceneKind::Settings => {
            app.surfaces.config_focus = crate::shell::overlays::ConfigFocus::Categories;
            app.surfaces.config_category = 0;
            app.surfaces.config_hover_index = None;
            let active_category =
                crate::shell::overlays::ConfigCategory::from_index(app.surfaces.config_category);
            if active_category == crate::shell::overlays::ConfigCategory::Appearance {
                app.surfaces.config_detail_index =
                    crate::shell::config::color_scheme_index(&app.surfaces.color_scheme);
            } else {
                app.surfaces.config_detail_index = 0;
            }
            app.surfaces.config_scroll = 0;
            app.surfaces.config_detail_scroll = 0;
            app.surfaces.config_dropdown = None;
            Some(AgentRequest::QueryWebSearchConfig)
        }
        SceneKind::Dashboard => {
            app.surfaces.host_modal_follow = true;
            app.surfaces.host_focus = crate::shell::overlays::DashboardFocus::Detail;
            app.viewport.host_console_log.clear();
            app.surfaces.host_kill_confirm = None;
            app.surfaces.host_kill_confirm_id = None;
            None
        }
        // The log scene reads state the transcript already holds; entering it
        // asks the backend for nothing. The empty desk asks for nothing either:
        // it is the absence of a subject, and everything it shows
        // (`host_sessions`, readiness) already streams in unconditionally
        //.
        SceneKind::CommandLog
        | SceneKind::Diff
        | SceneKind::Help
        | SceneKind::Home
        | SceneKind::Thread
        | SceneKind::Subagent => None,
    };
    if let Some(request) = request
        && !app.send_intent(request)
    {
        show_local_toast(
            app,
            "Could not refresh view: backend disconnected.".to_string(),
            true,
            std::time::Duration::from_millis(3200),
        );
    }
    let _ = runtime;
}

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

/// Open or focus the Vim-style hyperlinked Help manual tab.
pub(crate) fn open_help_tab(app: &mut App) {
    if app.open_help_reference() {
        return;
    }
    show_local_toast(
        app,
        "Finish or dismiss the pending prompt before opening Help.",
        false,
        std::time::Duration::from_millis(2800),
    );
}

/// Toggle the Help manual tab from `F1` / `Alt-h` / bottom client bar:
/// opens or focuses the Help tab; when already standing in Help, closes it to
/// return to the previous tab.
pub(crate) fn toggle_help_tab(app: &mut App, runtime: &UiRuntime, viewed_session_id: &str) {
    if app.current_scene() == crate::shell::surfaces::SceneKind::Help
        && app.active_dialog().is_none()
    {
        let _ = super::tabs::handle_close_tab(app, runtime, viewed_session_id);
        return;
    }
    open_help_tab(app);
}

/// Fetch saved threads over the session-free control plane when the client has
/// no subscribed thread yet (e.g. opened `Threads` from a fresh Blank Tab).
fn refresh_threads_via_control_plane(app: &App, runtime: &UiRuntime) {
    let tx = app.link.tx.clone();
    let mutations = runtime.mutations.clone();
    let dirty = (runtime.dirty.clone(), runtime.dirty_notify.clone());
    let workspace = app.session.project_scope.clone();
    let active_id = app.session.current_session_id.clone();
    tokio::spawn(async move {
        let filter = nuo_protocol::ThreadFilter {
            role: None,
            workspace,
        };
        let outcome = crate::shell::client::send_control_over_link(
            &tx,
            crate::shell::client::ControlRequest::ListThreads { filter },
        )
        .await;
        if let Ok(reply) = outcome
            && let Some(payload) = reply.payload
            && let Ok(rows) = serde_json::from_str::<Vec<nuo_protocol::MonitoredThread>>(&payload)
        {
            let overviews: Vec<nuo_protocol::ThreadOverview> = rows
                .into_iter()
                .map(|row| nuo_protocol::ThreadOverview {
                    active: !active_id.is_empty() && row.id == active_id,
                    id: row.id,
                    title: row.title,
                    overview: row.overview,
                    created_at: row.created_at,
                    updated_at: row.updated_at,
                    message_count: row.message_count,
                    parent_id: row.parent_id,
                    origin: row.origin,
                    digest: row.digest,
                })
                .collect();
            mutations
                .send(crate::shell::event_loop::AppMutation::SessionsOverview(
                    overviews,
                ))
                .await;
            dirty.0.store(true, std::sync::atomic::Ordering::SeqCst);
            dirty.1.notify_one();
        }
    });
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
                let d = app
                    .surfaces
                    .surfaces
                    .dlg_mut::<crate::shell::surfaces::HistorySearchDialog>();
                d.index = 0;
                d.scroll = 0;
                d.follow = true;
                d.reset_preview();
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
        DialogKind::Threads => {
            if app.has_session() {
                Some(AgentRequest::QueryThreadsOverview)
            } else {
                refresh_threads_via_control_plane(app, runtime);
                None
            }
        }
        // A thread dialog fetches its projection through the one path a
        // restored dialog also takes ( `[INV-SURFACE-12]`).
        _ => app.thread_dialog_refresh(id, viewed_session_id),
    };
    if let Some(request) = request
        && !app.send_intent(request)
        && (app.has_session() || app.link.link_down)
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
            app.open_or_replace_blank_tab(crate::shell::surfaces::ClientTab::dashboard());
        }
        SceneKind::Settings => {
            app.refresh_theme_files();
            app.open_or_replace_blank_tab(crate::shell::surfaces::ClientTab::settings());
        }
        SceneKind::Help => {
            app.open_or_replace_blank_tab(crate::shell::surfaces::ClientTab::help());
        }
        SceneKind::Blank => {
            app.open_blank_tab();
        }
        _ => {
            app.switch_scene(scene);
        }
    }
    app.threads.selection = SelectionState::None;
    // Thread focus plane is owned by `ThreadInstance` and must survive
    // leaving to Dashboard/Settings/Blank and returning to Thread without clobbering.
    if !matches!(
        scene,
        SceneKind::Thread | SceneKind::Dashboard | SceneKind::Settings | SceneKind::Blank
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
            if app
                .active_settings_page()
                .is_some_and(|page| page.is_appearance())
            {
                app.surfaces.config_detail_index = app.color_scheme_index();
            } else {
                app.surfaces.config_detail_index = 0;
            }
            app.surfaces.config_scroll = 0;
            app.surfaces.config_detail_scroll = 0;
            app.surfaces.config_dropdown = None;
            app.has_session().then_some(AgentRequest::QueryPluginConfig)
        }
        SceneKind::Dashboard => {
            app.surfaces.host_modal_follow = true;
            app.surfaces.host_focus = crate::shell::overlays::DashboardFocus::Detail;
            app.viewport.host_console_log.clear();
            app.surfaces.host_kill_confirm = None;
            app.surfaces.host_kill_confirm_id = None;
            None
        }
        SceneKind::CommandLog
        | SceneKind::Diff
        | SceneKind::Help
        | SceneKind::Blank
        | SceneKind::Thread
        | SceneKind::Subagent => None,
    };
    if let Some(request) = request
        && !app.send_intent(request)
        && (app.has_session() || app.link.link_down)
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

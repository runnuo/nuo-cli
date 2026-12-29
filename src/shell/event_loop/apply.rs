//! The mutation applier: the **sole writer** of `App`.
//!
//! Every [`AppMutation`] — produced in-loop by the wire translators, or
//! delivered over the inbox by an out-of-loop producer (link lifecycle,
//! control-verb receipts, a blocking task) — lands here. The applier is
//! deliberately mechanical: the translator pre-builds payloads (attribution,
//! effort, positions, fallback messages, disclosure defaults); the applier
//! executes the edit against `App` and maintains the two bookkeeping facts the
//! render loop consumes — the height-cache invalidation and the "transcript
//! changed" flag that drives bottom-follow scrolling.
mod transcript;
pub(crate) use transcript::apply_transcript_for;

use crate::shell::app::App;
use crate::shell::event_loop::mutations::{AppMutation, ChromeEdit};

use nuo_view::phase::Phase;

/// Register the client-local verbs the server registry does not own
/// ).
///
/// `/restart` and `/update` never cross the wire, so they cannot live in the
/// server's action manifest. They still have to be *discoverable*, and the
/// completion menu is fed by the server catalog — so the client folds its own
/// two entries in when the catalog arrives. Both are `Reading`: neither writes a
/// durable agent fact, which is exactly why intercepting them before dispatch is
/// safe.
fn merge_client_local_commands(catalog: &mut nuo_protocol::CommandCatalog) {
    const LOCAL: [(&str, &str); 2] = [
        (
            "/restart",
            "Replace this nuo in place and keep every tab, draft, and scroll position",
        ),
        (
            "/update",
            "Check for, verify, and install the newest nuo release in the background",
        ),
    ];
    for (name, summary) in LOCAL {
        if catalog.find(name).is_some() {
            continue;
        }
        catalog.commands.push(nuo_protocol::CommandSpec {
            name: name.to_string(),
            summary: summary.to_string(),
            effect: nuo_protocol::CommandEffect::Reading,
            verb_effect: nuo_protocol::CommandEffect::Reading,
            ..nuo_protocol::CommandSpec::default()
        });
    }
}

/// Apply every mutation in order. Returns whether any of them changed
/// something a frame must observe (the loop ORs this into its dirty
/// computation). No mutation is skipped because an earlier one was a no-op.
pub(crate) fn apply_all(app: &mut App, mutations: impl IntoIterator<Item = AppMutation>) -> bool {
    let mut changed = false;
    for mutation in mutations {
        changed |= apply(app, mutation);
    }
    changed
}

/// Apply one mutation. Returns whether anything changed that a frame must
/// observe (the loop ORs this into its dirty computation).
pub(crate) fn apply(app: &mut App, mutation: AppMutation) -> bool {
    match mutation {
        AppMutation::Transcript { thread_id, edit } => {
            apply_transcript_for(app, thread_id.as_deref(), edit)
        }

        // ---- Chrome / round lifecycle -------------------------------------
        AppMutation::ChromeEdit { thread_id, edit } => {
            apply_chrome_mutation(app, thread_id.as_deref(), edit)
        }
        AppMutation::ToolRecommendations { thread_id, entries } => {
            let (Some(inst), is_fg) = app.threads.resolve_mut(Some(&thread_id)) else {
                return false;
            };
            inst.recommendations = entries;
            is_fg
        }
        AppMutation::SetRoundCount { thread_id, round } => {
            let (Some(inst), is_fg) = app.threads.resolve_mut(thread_id.as_deref()) else {
                return false;
            };
            inst.round_count = round;
            is_fg
        }

        // ---- Session / thread lifecycle -----------------------------------
        AppMutation::Harness {
            thread_id,
            snapshot,
        } => apply_harness_snapshot(app, thread_id.as_deref(), snapshot),
        AppMutation::SessionPhase { thread_id, phase } => {
            apply_session_phase(app, thread_id.as_deref(), phase)
        }
        AppMutation::ThreadSubscribed { thread_id, phase } => {
            super::apply_link::apply_thread_subscribed(app, thread_id, phase)
        }
        AppMutation::CommandCatalog(catalog) => {
            app.composer.command_catalog = catalog;
            merge_client_local_commands(&mut app.composer.command_catalog);
            true
        }
        AppMutation::HarnessUnattended { thread_id, enabled } => {
            let (Some(inst), is_fg) = app.threads.resolve_mut(thread_id.as_deref()) else {
                return false;
            };
            inst.unattended = enabled;
            is_fg
        }
        AppMutation::HarnessConfined {
            thread_id,
            confined,
        } => {
            let (Some(inst), is_fg) = app.threads.resolve_mut(thread_id.as_deref()) else {
                return false;
            };
            inst.confined = confined;
            is_fg
        }
        AppMutation::ClearSwitchingSession => {
            app.session.switching_session = None;
            true
        }
        AppMutation::LiveSession {
            previous_id,
            next_id,
        } => apply_live_session(app, previous_id, next_id),
        AppMutation::SessionsOverview(sessions) => apply_sessions_overview(app, sessions),
        AppMutation::ReconcileMissingDrafts(missing) => {
            let active = app.session.current_session_id.clone();
            app.surfaces
                .drafts
                .reconcile_missing(&missing, Some(active.as_str()));
            false
        }
        AppMutation::ForgetDeletedThreadDraft(thread_id) => {
            app.surfaces.thoughts.forget(&thread_id);
            app.surfaces.drafts.forget(&thread_id);
            app.surfaces.drafts.flush();
            false
        }
        AppMutation::OpenSessionsPanel => {
            app.link.open_sessions_signal = true;
            true
        }
        AppMutation::OpenTreePanel => {
            app.link.open_tree_signal = true;
            true
        }
        AppMutation::SessionDetail(detail) => apply_session_detail(app, detail),
        AppMutation::ConnectionDetail(detail) => apply_connection_detail(app, detail),
        AppMutation::SessionTree(tree) => {
            app.threads.session_tree = tree;
            true
        }
        AppMutation::SessionContext(snapshot) => {
            app.threads.session_context = Some(snapshot);
            true
        }
        AppMutation::CompletionSignal(signal) => {
            app.composer.backend_completion_signal = Some(signal);
            true
        }
        AppMutation::HostSessions(rows) => apply_host_sessions(app, rows),

        // ---- Permission / question / human-in-the-loop --------------------
        AppMutation::QueuePermission {
            thread_id,
            request,
            parent_call_id,
        } => apply_queue_permission(app, thread_id, request, parent_call_id),
        AppMutation::QueueQuestion {
            thread_id,
            request,
            parent_call_id,
        } => apply_queue_question(app, thread_id, request, parent_call_id),
        AppMutation::QueueInput { thread_id, request } => {
            app.human.pending_inputs.push(thread_id, request);
            true
        }
        AppMutation::ClearPermissions => {
            app.human.pending_permissions.clear();
            app.threads.clear_awaiting_user_phases();
            app.session
                .running_sessions
                .retain(|id| app.threads.get(id).is_none_or(|t| t.is_responding()));
            true
        }
        AppMutation::BackgroundTaskStarted {
            thread_id,
            id,
            label,
            started_at_ms,
        } => {
            let (Some(inst), is_fg) = app.threads.resolve_mut(thread_id.as_deref()) else {
                return false;
            };
            inst.upsert_background_task(id, label, started_at_ms);
            is_fg
        }
        AppMutation::BackgroundTaskCompleted {
            thread_id,
            id,
            success,
            exit_code,
            duration_secs,
        } => {
            let (Some(inst), is_fg) = app.threads.resolve_mut(thread_id.as_deref()) else {
                return false;
            };
            inst.complete_background_task(&id, success, exit_code, duration_secs);
            is_fg
        }
        AppMutation::BackgroundTaskDismissSettled => {
            app.dismiss_settled_background_tasks();
            true
        }

        // ---- Dispatch queue / steers --------------------------------------
        AppMutation::DispatchRemoved {
            session_id,
            input_id,
        } => apply_dispatch_removed(app, session_id, input_id),
        AppMutation::SteerMissed {
            session_id,
            input_id,
        } => apply_steer_missed(app, session_id, input_id),
        AppMutation::SteerCancelledRestored {
            session_id,
            input_id,
        } => apply_steer_cancelled_restored(app, session_id, input_id),
        AppMutation::SteerCancelFailedCleared {
            session_id,
            input_id,
        } => apply_steer_cancel_failed_cleared(app, session_id, input_id),
        AppMutation::DispatchQueued {
            session_id,
            input_id,
        } => apply_dispatch_queued(app, session_id, input_id),
        AppMutation::QueueSnapshot {
            session_id,
            items,
            paused,
        } => apply_queue_snapshot(app, session_id, items, paused),

        // ---- Provider / config --------------------------------------------
        AppMutation::InputHistory(rows) => apply_input_history(app, rows),
        AppMutation::RouteSettings {
            provider_id,
            model,
            overrides,
        } => apply_route_settings(app, provider_id, model, overrides),
        AppMutation::KeyStatus(status) => {
            app.surfaces.key_status = status;
            true
        }
        AppMutation::ProviderPicker(snapshot) => apply_provider_picker(app, snapshot),
        AppMutation::ProviderSwitched {
            thread_id,
            provider,
            model,
            effort,
            thinking,
        } => {
            let (Some(inst), is_fg) = app.threads.resolve_mut(thread_id.as_deref()) else {
                return false;
            };
            inst.current_provider = provider;
            inst.current_model = model;
            if let Some(snapshot) = inst.session_context.as_mut() {
                snapshot.model.image_pause = None;
            }
            inst.current_effort = effort;
            inst.current_thinking = thinking;
            is_fg
        }
        AppMutation::PluginConfigUpdated(view) => {
            let views = &mut app.surfaces.plugin_configs;
            match views
                .iter_mut()
                .find(|existing| existing.plugin_id == view.plugin_id)
            {
                Some(existing) => *existing = *view,
                None => views.push(*view),
            }
            true
        }
        AppMutation::PluginConfig(views) => {
            app.surfaces.plugin_configs = views;
            // A startup `nuo settings <name>` request was held until the page
            // list existed, because the list's length and order depend on
            // which plugins the server reports.
            if let Some(name) = app.surfaces.pending_settings_category.take() {
                let pages = app.settings_pages();
                match nuo_view::views::settings::resolve_category(&name, &pages) {
                    Some(index) => {
                        app.surfaces.config_category = index;
                        app.surfaces.config_detail_index = 0;
                        app.surfaces.config_detail_scroll = 0;
                        app.surfaces.config_hover_index = None;
                    }
                    None => {
                        crate::shell::event_loop::sync::show_local_toast(
                            app,
                            format!("Unknown settings page `{name}`"),
                            true,
                            std::time::Duration::from_millis(2600),
                        );
                    }
                }
            }
            true
        }
        AppMutation::ServerEndpoints(report) => apply_server_endpoints(app, report),

        // ---- Overlay / dialog / trust -------------------------------------
        AppMutation::Oauth(signal) => {
            apply_oauth(app, signal);
            true
        }
        AppMutation::TrustReviewAttestationError { thread_id, message } => {
            let (Some(inst), is_fg) = app.threads.resolve_mut(thread_id.as_deref()) else {
                return false;
            };
            crate::shell::trust_review::reconcile::note_attestation_error(inst, message) && is_fg
        }

        // ---- Telemetry / usage --------------------------------------------
        AppMutation::TokenReport(report) => {
            app.threads.token_report = report;
            true
        }
        AppMutation::ContextPlan(plan) => {
            app.threads.context_plan = plan;
            app.threads.context_plan_loaded = true;
            true
        }
        AppMutation::UsageStats(report) => apply_usage_stats(app, report),
        AppMutation::UsageFailed(_error) => {
            app.telemetry.usage_loading = false;
            true
        }
        AppMutation::ProviderQuotas(snapshot) => apply_provider_quotas(app, snapshot),
        AppMutation::ContextTokens {
            session_id,
            snapshot,
        } => {
            app.telemetry
                .context_tokens_by_session
                .insert(session_id, snapshot);
            true
        }
        AppMutation::ClearContextTokens { thread_id } => {
            if let Some(ref tid) = thread_id {
                app.telemetry.context_tokens_by_session.remove(tid);
            } else {
                app.telemetry.context_tokens_by_session.clear();
            }
            // A plan belongs to one thread's `Agent`. Leaving it installed across
            // a session change is the exact failure the reply's `thread_id` guard
            // exists to prevent — the guard rejects the *reply*, so the stale
            // value must go with the session it described.
            let (Some(inst), is_fg) = app.threads.resolve_mut(thread_id.as_deref()) else {
                return false;
            };
            inst.context_plan = None;
            inst.context_plan_loaded = false;
            is_fg
        }

        // ---- Notices / link / process -------------------------------------
        AppMutation::NoticeDisclosure(rendered) => apply_notice_disclosure(app, rendered),
        AppMutation::Quit => {
            app.link
                .should_quit
                .store(true, std::sync::atomic::Ordering::SeqCst);
            true
        }
        AppMutation::LinkLost { loss } => apply_link_lost(app, loss),
        AppMutation::PersistenceHealth(health) => {
            app.session.persistence_health = health;
            true
        }
        AppMutation::ServerPhase(phase) => super::apply_link::apply_server_phase(app, phase),
        AppMutation::LinkPhase(phase) => {
            if app.link.phase != phase {
                app.link.phase = phase;
                app.link.phase_since = std::time::Instant::now();
            }
            true
        }
        AppMutation::LinkEstablished {
            server_id,
            server_version,
            server_protocol,
            server_phase,
            persistence_health,
            req_tx,
        } => super::apply_link::apply_link_established(
            app,
            server_id,
            server_version,
            server_protocol,
            server_phase,
            persistence_health,
            req_tx,
        ),
        AppMutation::SubscribeRefused(error) => {
            super::apply_link::apply_subscribe_refused(app, error)
        }
        AppMutation::PickRequired(threads) => super::apply_link::apply_pick_required(app, threads),
        AppMutation::HostConsole(line) => {
            app.viewport.host_console_log.push(line);
            true
        }
    }
}

/// Whether `thread_id` belongs to the tab the user is currently looking at.
///
/// When tabs are mounted, only the active tab's thread is viewed — so a
/// resident foreground thread that finishes while the user is on `Dashboard`
/// or `Settings` is treated as unseen and earns its TabBar outcome tint.
///
/// A client with no tab falls back to `is_fg` **only while it is in a chat
/// scene**: that combination is the headless harness, which mounts no tab but
/// does stand on a thread. The empty desk has no tab and is not a chat scene,
/// so a thread finishing there is unseen — nothing on the desk is viewing it
/// ( `[INV-HOME-03]`). Reading the scene rather than the tab count is
/// what keeps those two cases apart now that both are reachable.
fn is_viewed_thread_tab(app: &App, thread_id: &str, is_fg: bool) -> bool {
    match app
        .surfaces
        .surfaces
        .active_tab()
        .and_then(|tab| tab.thread_id())
    {
        Some(active_id) => active_id == thread_id,
        None => app.current_scene().is_chat_pane() && is_fg,
    }
}

/// Apply a chrome edit directly to the target [`ThreadInstance`] and mirror the
/// resulting running state into the session-keyed bookkeeping the keymap and
/// queue bar consume ( `[INV-INSTANCE-01]` / `[INV-INSTANCE-02]`).
fn apply_chrome_mutation(app: &mut App, thread_id: Option<&str>, edit: ChromeEdit) -> bool {
    let is_turn_perf = matches!(edit, ChromeEdit::TurnPerformance(_));
    let is_round_started = matches!(
        edit,
        ChromeEdit::RoundLifecycle { running: true, .. }
            | ChromeEdit::TurnStarted { .. }
            | ChromeEdit::StreamStarted
    );
    let is_round_completed = matches!(edit, ChromeEdit::RoundCompleted(_));
    let is_round_failed = matches!(edit, ChromeEdit::RoundFailed);
    let is_lifecycle_stop = matches!(edit, ChromeEdit::RoundLifecycle { running: false, .. });
    let (Some(inst), is_fg) = app.threads.resolve_mut(thread_id) else {
        return false;
    };
    let prev_running = inst.is_responding();
    let prev_attention = inst.phase == Some(Phase::AwaitingUser);
    let resolved_id = inst.key.id.clone();

    inst.apply_chrome_edit(edit);

    let now_running = inst.is_responding();
    let now_attention = inst.phase == Some(Phase::AwaitingUser);

    let prev_outcome = app.session.unseen_outcomes.get(&resolved_id).copied();
    let is_viewed_tab = is_viewed_thread_tab(app, &resolved_id, is_fg);
    if !resolved_id.is_empty() {
        if is_round_completed {
            app.resolve_thread_retry_notices(&resolved_id);
        }
        if is_round_started {
            app.session.unseen_outcomes.remove(&resolved_id);
        } else if !is_viewed_tab {
            if is_round_failed {
                app.session.unseen_outcomes.insert(
                    resolved_id.clone(),
                    crate::shell::app::workspaces::UnseenOutcome::Failed,
                );
            } else if is_round_completed
                || (is_lifecycle_stop && prev_running && !now_running && prev_outcome.is_none())
            {
                app.session.unseen_outcomes.insert(
                    resolved_id.clone(),
                    crate::shell::app::workspaces::UnseenOutcome::Succeeded,
                );
            }
        }
    }
    let now_outcome = app.session.unseen_outcomes.get(&resolved_id).copied();

    if !is_turn_perf && !resolved_id.is_empty() {
        if now_running {
            app.session.running_sessions.insert(resolved_id);
        } else {
            app.session.running_sessions.remove(&resolved_id);
        }
    }
    // Foreground chrome changes repaint the activity/model bar. Background
    // threads request a repaint whenever their Tier 1 TabBar status changes
    // (Running, Attention, Succeeded, Failed, or Idle).
    is_fg
        || prev_running != now_running
        || prev_attention != now_attention
        || prev_outcome != now_outcome
}

/// Fold a harness snapshot into the loop-status, trust posture, and review
/// surface of its thread.
///
/// Residency is the point: the snapshot is written to the *thread it belongs
/// to*, and the review surface is mounted on (or retired from) that same
/// thread. A background tab that owes a decision therefore keeps owing it —
/// parked, not lost — and a tab whose content was just trusted stops owing it.
fn apply_harness_snapshot(
    app: &mut App,
    thread_id: Option<&str>,
    snapshot: nuo_protocol::HarnessSnapshot,
) -> bool {
    let (Some(inst), is_fg) = app.threads.resolve_mut(thread_id) else {
        return false;
    };
    inst.loop_status = snapshot.loop_status;
    inst.unattended = snapshot.unattended;
    inst.confined = snapshot.confined;
    inst.harness_retry_pending = snapshot.retry_pending;
    if let Some(role) = snapshot.role {
        let changed = inst.current_role.as_deref() != Some(role.as_str());
        inst.current_role = Some(role);
        if let Some(name) = snapshot.agent_name.filter(|n| !n.trim().is_empty()) {
            inst.current_agent_name = Some(name);
        } else if changed {
            inst.current_agent_name = None;
        }
    } else if let Some(name) = snapshot.agent_name.filter(|n| !n.trim().is_empty()) {
        inst.current_agent_name = Some(name);
    }
    inst.current_room = snapshot.room;
    let has_workspace = snapshot.workspace.is_some();
    let role_or_workspace_reported = has_workspace || inst.current_role.is_some();
    if let Some(ws) = snapshot.workspace {
        inst.current_workspace = nuo_view::chrome::tilde_home(std::path::Path::new(&ws));
    } else if inst.current_role.is_some() {
        inst.current_workspace.clear();
    }
    inst.workspace_security = snapshot.workspace_security;
    let review_changed = crate::shell::trust_review::reconcile::reconcile(inst);
    let recorded_mode =
        role_or_workspace_reported.then(|| crate::shell::last_conversation::LastConversationMode {
            role: inst.current_role.clone(),
            agent_name: inst.current_agent_name.clone(),
            room: inst.current_room.clone(),
            unattended: inst.unattended,
            confined: inst.confined,
            needs_workspace: !inst.current_workspace.is_empty(),
        });
    if let Some(mode) = recorded_mode
        && is_fg
    {
        app.session.last_conversation.record(mode);
    }
    // A review that appeared or retired on a background tab still changes what
    // its TabBar pill must say, so the frame is dirty either way.
    is_fg || review_changed
}

fn apply_session_phase(
    app: &mut App,
    thread_id: Option<&str>,
    phase: nuo_protocol::ThreadPhase,
) -> bool {
    let (Some(inst), is_fg) = app.threads.resolve_mut(thread_id) else {
        return false;
    };
    let resolved_id = inst.key.id.clone();
    let is_failed = matches!(phase, nuo_protocol::ThreadPhase::Failed { .. });
    if !is_fg {
        let ready = phase == nuo_protocol::ThreadPhase::Ready;
        inst.session_phase = phase;
        let is_viewed_tab = is_viewed_thread_tab(app, &resolved_id, false);
        let prev_outcome = app.session.unseen_outcomes.get(&resolved_id).copied();
        if is_failed && !is_viewed_tab && !resolved_id.is_empty() {
            app.session.unseen_outcomes.insert(
                resolved_id.clone(),
                crate::shell::app::workspaces::UnseenOutcome::Failed,
            );
        }
        let outcome_changed =
            app.session.unseen_outcomes.get(&resolved_id).copied() != prev_outcome;
        if ready && let Some(tid) = thread_id {
            if let Some(room_cmd) = app.session.pending_room_commands.remove(tid) {
                let _ = app.send_intent_to(tid, nuo_protocol::AgentRequest::SlashCommand(room_cmd));
            }
            let _ = app.send_intent_to(
                tid,
                nuo_protocol::AgentRequest::QueueSnapshot {
                    thread_id: tid.to_string(),
                },
            );
        }
        return outcome_changed;
    }
    let failed = match &phase {
        nuo_protocol::ThreadPhase::Failed { message, .. } => Some(message.clone()),
        _ => None,
    };
    let ready = phase == nuo_protocol::ThreadPhase::Ready;
    if app.threads.session_phase != phase {
        app.threads.session_phase = phase;
        app.session.thread_phase_since = std::time::Instant::now();
    }
    if is_failed && !is_viewed_thread_tab(app, &resolved_id, true) && !resolved_id.is_empty() {
        app.session.unseen_outcomes.insert(
            resolved_id,
            crate::shell::app::workspaces::UnseenOutcome::Failed,
        );
    }
    if ready {
        app.session.switching_session = None;
        let current_tid = app.session.current_session_id.clone();
        if let Some(room_cmd) = app.session.pending_room_commands.remove(&current_tid) {
            let _ = app.send_intent_to(
                &current_tid,
                nuo_protocol::AgentRequest::SlashCommand(room_cmd),
            );
        }
        let queued: Vec<_> = std::mem::take(&mut app.composer.pending_prompts);
        for request in queued {
            let _ = app.send_intent(request);
        }
        // A snapshot is an event, so a client that attaches to an
        // already-live session never saw the queue changes that
        // produced the driver's current queue: without this read the
        // projection stays empty while items sit queued and ship at the
        // next boundary — the user is shown "nothing pending" and then
        // gets prompt they did not see coming.
        let _ = app.send_intent(nuo_protocol::AgentRequest::QueueSnapshot {
            thread_id: app.session.current_session_id.clone(),
        });
    }
    if let Some(message) = failed {
        // A post-Welcome failure is a disclosure, not a death.
        let tid = app.session.current_session_id.clone();
        app.record_thread_notice(
            &tid,
            crate::shell::app::notice_catalog::ClientNotice::SessionPrepFailed { detail: message },
        );
        app.session.switching_session = None;
    }
    true
}

/// Record the live session move and rebase only the tab carrying the session
/// being left ( `[INV-TAB-13]`).
fn apply_live_session(app: &mut App, previous_id: String, next_id: String) -> bool {
    app.rekey_thread_workspace(&previous_id, &next_id);
    app.session.live_session_id = next_id.clone();
    if app.session.current_session_id == previous_id {
        app.session.current_session_id = next_id.clone();
    }
    // `[INV-TAB-13]`: address the tab by the session it is *leaving*.
    // Rebasing "the active tab" is the ghost-tab generator — the active
    // tab may already be a replacement that has nothing to do with this
    // switch. No matching tab means this receipt is for a session the
    // client no longer shows, so there is nothing to rebase.
    if app
        .surfaces
        .surfaces
        .rebase_thread_tab(&previous_id, &next_id)
    {
        // Only the rebased tab loses its title: the new session has no
        // authentic title yet. Titles of untouched tabs are
        // never collateral damage.
        app.surfaces.surfaces.clear_tab_title(&next_id);
    }
    true
}

fn apply_queue_permission(
    app: &mut App,
    thread_id: String,
    request: nuo_protocol::PermissionRequest,
    parent_call_id: Option<String>,
) -> bool {
    if let Some(parent) = parent_call_id {
        app.human
            .subagent_permission_parent
            .insert(request.id.clone(), parent);
    }
    app.human.pending_permissions.push(thread_id, request);
    true
}

fn apply_queue_question(
    app: &mut App,
    thread_id: String,
    request: nuo_protocol::UserQuestionRequest,
    parent_call_id: Option<String>,
) -> bool {
    if let Some(parent) = parent_call_id {
        app.human
            .subagent_question_parent
            .insert(request.id.clone(), parent);
    }
    app.human.pending_questions.push(thread_id, request);
    true
}

/// The single terminal path for an outbox item.
///
/// Clearing the deletion-intent flag here (rather than in each fate arm) is
/// what makes the flag structurally unable to outlive its item: whichever
/// event ends this id — admitted, missed, cancelled, cancel-failed — the row
/// leaves through this mutation, so the flag leaves with it.
fn apply_dispatch_removed(app: &mut App, session_id: String, input_id: String) -> bool {
    app.composer
        .suppress_steer_restore
        .remove(&(session_id.clone(), input_id.clone()));
    app.remove_dispatch(&session_id, &input_id);
    true
}

/// A steer missed the targeted round: restore its row to the composer draft,
/// never re-queue it as follow-up.
fn apply_steer_missed(app: &mut App, session_id: String, input_id: String) -> bool {
    // Steer is ephemeral to the targeted round. If admission
    // missed the round window, the outbox `Steering` row is removed
    // and the text is restored to the composer draft — never
    // re-queued as follow-up. There is no transcript
    // entry to purge: busy-Enter steers are never staged in the
    // thread until `SteerAdmitted`.
    //
    // The deletion-intent flag cannot outlive the item: this arm ends
    // the id directly (it does not route through `DispatchRemoved`), so
    // it clears the flag itself — **after** consulting it. A steer the
    // user deleted (or cleared) must not resurrect its text here; the
    // old code removed the flag first and then restored unconditionally,
    // which made every deletion of a missed steer undo itself.
    let suppress = app
        .composer
        .suppress_steer_restore
        .remove(&(session_id.clone(), input_id.clone()));
    // The **row is the payload** (text + attachments), so the restore
    // must read it before it leaves. If it is already gone the message
    // is unrecoverable and the user must be told: silence here is a
    // prompt vanishing with no transcript row, no draft, and no
    // receipt. (A full-replace `QueueSnapshot` used to delete pending
    // steers, which made this arm silently drop the text.)
    let restored = app.take_steer_row(&session_id, &input_id);
    if app.session.live_session_id == session_id && !suppress {
        match restored {
            Some(item) => {
                app.adopt_as_draft(
                    item.text,
                    item.images,
                    item.text_pastes,
                    crate::shell::app::DraftAdoption::StashCurrent,
                );
                // Through the catalog funnel ([INV-NOTICE-08]), so the
                // ack is retained in the notice log rather than flashed
                // from a raw field write and lost.
                app.record_thread_notice(
                    &session_id,
                    crate::shell::app::notice_catalog::ClientNotice::SteerMissedRoundRestored,
                );
            }
            None => {
                app.record_thread_notice(
                    &session_id,
                    crate::shell::app::notice_catalog::ClientNotice::SteerContentLost,
                );
            }
        }
    }
    app.remove_dispatch(&session_id, &input_id);
    true
}

/// A pending steer was cancelled before admission: remove the outbox row and
/// restore the text only for a recall, never for a deletion.
fn apply_steer_cancelled_restored(app: &mut App, session_id: String, input_id: String) -> bool {
    // A pending steer was cancelled before admission (SteerCancelled).
    // Remove the outbox `Steering` row; restore the text to the
    // composer only for a *recall*, never for a deletion — the modal's
    // `D` flags `suppress_steer_restore` so a deleted steer cannot
    // resurrect itself.
    let suppress = app
        .composer
        .suppress_steer_restore
        .remove(&(session_id.to_string(), input_id.to_string()));
    let restored = app.take_steer_row(&session_id, &input_id);
    if app.session.live_session_id == session_id && !suppress {
        match restored {
            Some(item) => {
                app.adopt_as_draft(
                    item.text,
                    item.images,
                    item.text_pastes,
                    crate::shell::app::DraftAdoption::StashCurrent,
                );
            }
            // A *recall* that finds no row lost the content the user
            // asked to get back. Say so instead of no-oping. (A
            // deletion is different: `suppress` is set, and consuming
            // the content is exactly what was asked for.)
            None => {
                app.record_thread_notice(
                    &session_id,
                    crate::shell::app::notice_catalog::ClientNotice::SteerContentLost,
                );
            }
        }
    }
    app.remove_dispatch(&session_id, &input_id);
    true
}

/// The cancel lost the race: the steer will be admitted after all.
fn apply_steer_cancel_failed_cleared(app: &mut App, session_id: String, input_id: String) -> bool {
    // The cancel lost the race: the steer will be admitted after all.
    //
    // The deletion-intent flag may not outlive its **item**
    // (`[INV-STEER-07]`). While the row is still staged, the admission
    // that follows ends the id and clears the flag in `DispatchRemoved`,
    // so clearing it here would be premature: it would make "the cancel
    // lost" indistinguishable from "no cancel was requested", and a
    // later `SteerCancelled` in the same id's life would restore text
    // the user had deliberately deleted. If the row is already gone
    // (a delete removed it before the race resolved), nothing will ever
    // end this id again, so the flag must go now or it leaks.
    let row_alive = app.composer.pending_dispatch.iter().any(|item| {
        item.session_id == session_id
            && item.id == input_id
            && item.state == crate::shell::app::QueuedDispatchState::Steering
    });
    if !row_alive {
        app.composer
            .suppress_steer_restore
            .remove(&(session_id.clone(), input_id.clone()));
    }
    // One outcome, one disclosure. The row being gone means the user's
    // own gesture (delete / clear) already consumed the content and said
    // so; the admission that follows will end the id again and must not
    // add a "text lost" receipt for a loss that never happened. So the
    // race is disclosed only while the item is still live.
    if app.session.live_session_id == session_id && row_alive {
        // Through the catalog funnel ( / [INV-NOTICE-05]), so
        // the disclosure is *retained* in the notice log rather than
        // flashed and lost, and its wording/topic live in one place.
        app.record_thread_notice(
            &session_id,
            crate::shell::app::notice_catalog::ClientNotice::SteerCancelRaced,
        );
    }
    true
}

/// The server admitted an optimistic follow-up: settle the row back to
/// `Waiting` so it is once again server-owned.
fn apply_dispatch_queued(app: &mut App, session_id: String, input_id: String) -> bool {
    if let Some(item) = app
        .composer
        .pending_dispatch
        .iter_mut()
        .find(|item| item.session_id == session_id && item.id == input_id)
    {
        item.state = crate::shell::app::QueuedDispatchState::Waiting;
    }
    true
}

/// Authoritative replace of the rows the server owns, preserving every
/// client-owned row it has never heard of.
fn apply_queue_snapshot(
    app: &mut App,
    session_id: String,
    items: Vec<nuo_protocol::QueuedMessage>,
    paused: bool,
) -> bool {
    // Authoritative replace **of the rows the server owns**, preserving
    // every client-owned row it has never heard of.
    //
    // Ownership is a property of the state, not a heuristic:
    // `Waiting` is a projection of the server's `FollowUpQueue` (the
    // snapshot is the only writer that creates those rows outside a
    // test), while `Dispatching` (a `FollowUp` whose ack is still in
    // flight) and `Steering` (a busy-Enter steer, which the server
    // tracks in the *round*, never in this queue) exist only here.
    //
    // The old merge kept `Dispatching` alone, so any snapshot — and the
    // server sends one after *every* queue change, including the
    // `QueuePaused(true)` echo of merely opening the modal — silently
    // deleted every pending steer. The text then had nowhere to come
    // back from when `SteerUnavailable` arrived: the user's message was
    // lost with no transcript row, no composer draft, and no notice.
    let server_ids: std::collections::HashSet<&str> =
        items.iter().map(|queued| queued.id.as_str()).collect();
    let client_owned: Vec<crate::shell::app::QueuedDispatch> = app
        .composer
        .pending_dispatch
        .iter()
        .filter(|item| {
            item.session_id == session_id
                && match item.state {
                    crate::shell::app::QueuedDispatchState::Waiting => false,
                    crate::shell::app::QueuedDispatchState::Dispatching
                    | crate::shell::app::QueuedDispatchState::Steering => {
                        !server_ids.contains(item.id.as_str())
                    }
                }
        })
        .cloned()
        .collect();
    // Preserve the other sessions' relative order verbatim; this
    // session's block is rebuilt at the tail (all addressing is
    // session-filtered, so the global slot is not observable).
    let mut rebuilt: std::collections::VecDeque<crate::shell::app::QueuedDispatch> =
        std::collections::VecDeque::new();
    for item in app.composer.pending_dispatch.drain(..) {
        if item.session_id != session_id {
            rebuilt.push_back(item);
        }
    }
    for queued in items {
        rebuilt.push_back(crate::shell::app::QueuedDispatch {
            id: queued.id,
            session_id: session_id.clone(),
            state: crate::shell::app::QueuedDispatchState::Waiting,
            text: queued.display_text.unwrap_or(queued.text),
            queued_at_ms: queued.sent_at_ms,
            images: queued.images,
            text_pastes: Vec::new(),
        });
    }
    // Client-owned rows last: they are the newest, and a pending steer
    // is not the next item to ship (it waits on a turn boundary, not on
    // a round boundary).
    for item in client_owned {
        rebuilt.push_back(item);
    }
    app.composer.pending_dispatch = rebuilt;
    if paused {
        app.session.queue_blocked_sessions.insert(session_id);
    } else {
        app.session.queue_blocked_sessions.remove(&session_id);
    }
    true
}

/// Replace the persisted prompt history, scrubbing legacy slash invocations
/// when command recording is disabled.
fn apply_input_history(app: &mut App, rows: Vec<nuo_protocol::HistoryEntry>) -> bool {
    app.composer.input_history = if app.composer.input_history_record_commands {
        rows
    } else {
        // `[input_history] record_commands = false`: scrub any legacy
        // `/slash` invocations from the server snapshot so they stop
        // showing in the picker.
        rows.into_iter()
            .filter(|e| !e.text.starts_with('/'))
            .collect()
    };
    true
}

/// Prefill the model editor only while it is still open on the same route.
fn apply_route_settings(
    app: &mut App,
    provider_id: String,
    model: String,
    overrides: Option<nuo_protocol::model::CapabilityOverrides>,
) -> bool {
    // Prefill only if the editor is still open on the same route —
    // the answer is async, the operator may have moved on.
    if app.provider_editor.editor_target.as_deref() == Some(provider_id.as_str())
        && app.provider_editor.editor_model == model
    {
        app.provider_editor.editor_vision_override = overrides.as_ref().and_then(|o| o.vision);
        app.provider_editor.editor_tool_override = overrides.as_ref().and_then(|o| o.tool_call);
        true
    } else {
        false
    }
}

fn apply_provider_picker(app: &mut App, snapshot: nuo_protocol::ProviderPickerSnapshot) -> bool {
    let live_ids: std::collections::HashSet<&str> =
        snapshot.rows.iter().map(|r| r.id.as_str()).collect();
    app.telemetry
        .connection_details
        .retain(|id, _| live_ids.contains(id.as_str()));
    app.telemetry
        .connection_usages
        .retain(|id, _| live_ids.contains(id.as_str()));
    app.surfaces.connection_templates = snapshot
        .templates
        .iter()
        .map(nuo_view::providers::ConnectionTemplate::from_spec)
        .collect();
    app.surfaces.provider_picker = snapshot;
    app.surfaces.provider_picker_synced = true;
    app.surfaces
        .surfaces
        .dlg_mut::<crate::shell::surfaces::ModelsDialog>()
        .refreshing = false;
    app.surfaces
        .surfaces
        .dlg_mut::<crate::shell::surfaces::ConnectionsDialog>()
        .refreshing = false;
    true
}

/// Replace the thread overview, carrying through authentic titles and
/// clamping the cursor to the new list.
fn apply_sessions_overview(app: &mut App, sessions: Vec<nuo_protocol::ThreadOverview>) -> bool {
    for s in &sessions {
        if let Some(ref t) = s.title {
            let trimmed = t.trim();
            if !trimmed.is_empty() {
                app.surfaces.surfaces.update_tab_title(&s.id, trimmed);
            }
        }
    }
    // The current thread stays in the snapshot. The old
    // self-exclusion existed so the cursor landed on an *alternative*
    // thread, but it also deleted every branch forked out of the
    // attached thread: their `parent_id` named a row that was no longer
    // in the list, so the projection could not place them and promoted
    // them to unrelated roots — the exact relation the picker was
    // opened to inspect. A browser answers "where am I" as well as
    // "where can I go"; the attached row is marked current, and
    // selecting it is the idempotent focus-recovery path that already
    // existed for a re-selected session.
    app.surfaces.modal_index = app
        .surfaces
        .modal_index
        .min(sessions.len().saturating_sub(1));
    let live_ids: std::collections::HashSet<&str> =
        sessions.iter().map(|s| s.id.as_str()).collect();
    app.session
        .session_details
        .retain(|id, _| live_ids.contains(id.as_str()));
    app.session.sessions_overview = sessions;
    app.surfaces
        .surfaces
        .dlg_mut::<crate::shell::surfaces::SessionsDialog>()
        .loading = false;
    true
}

fn apply_session_detail(app: &mut App, detail: nuo_protocol::ThreadDetail) -> bool {
    if let Some(ref t) = detail.title {
        let trimmed = t.trim();
        if !trimmed.is_empty() {
            app.surfaces.surfaces.update_tab_title(&detail.id, trimmed);
        }
    }
    app.session
        .session_details
        .insert(detail.id.clone(), detail.clone());
    // Guard against stale/stray replies: only update the foreground detail slot
    // when the Threads info sub-view is inspecting this thread (or untargeted).
    let dlg = app
        .surfaces
        .surfaces
        .dlg::<crate::shell::surfaces::SessionsDialog>();
    let target_matches =
        dlg.info_detail && (dlg.detail_target.is_empty() || dlg.detail_target == detail.id);
    if !target_matches {
        return false;
    }
    let same_id = app.session.session_detail.as_ref().map(|s| &s.id) == Some(&detail.id);
    app.session.session_detail = Some(detail);
    if !same_id {
        app.surfaces
            .surfaces
            .dlg_mut::<crate::shell::surfaces::SessionsDialog>()
            .info_scroll = 0;
    }
    true
}

fn apply_connection_detail(app: &mut App, detail: nuo_protocol::ConnectionDetail) -> bool {
    // Keep the SWR cache warm so reopening the same connection renders
    // immediately without waiting on another client↔server round-trip.
    if !matches!(detail.usage, nuo_protocol::ConnectionUsageState::Fetching) {
        app.telemetry
            .connection_usages
            .insert(detail.name.clone(), detail.usage.clone());
    }
    app.telemetry
        .connection_details
        .insert(detail.name.clone(), detail.clone());
    // An answer goes to the dialog(s) inspecting that connection only; a late
    // answer for a connection no longer on screen is dropped. The
    // body scroll belongs to the reader and is never touched by an update.
    app.deliver_connection_detail(detail)
}

/// Fold the host's session rows into the app.
///
/// Returns whether anything a frame paints actually changed: an identical row
/// set must not request a repaint (`[INV-FLOW-03]` — a projection that claims
/// "changed" unconditionally turns every monitor frame into a full layout).
fn apply_host_sessions(app: &mut App, rows: Vec<nuo_protocol::MonitoredThread>) -> bool {
    let changed = app.session.host_sessions != rows;
    let open_thread_ids: std::collections::HashSet<String> = app
        .surfaces
        .surfaces
        .tabs()
        .iter()
        .filter_map(|tab| tab.thread_id().map(str::to_string))
        .collect();
    let prev_statuses: std::collections::HashMap<String, nuo_protocol::ThreadActivity> = app
        .session
        .host_sessions
        .iter()
        .map(|row| (row.id.clone(), row.status))
        .collect();

    for row in &rows {
        if let Some(ref t) = row.title {
            let trimmed = t.trim();
            if !trimmed.is_empty() {
                app.surfaces.surfaces.update_tab_title(&row.id, trimmed);
            }
        }
        // Cold/unsubscribed open background tabs get their terminal outcomes
        // from monitor transitions (`Running` -> `Idle` / `Failed`).
        let is_subscribed =
            app.threads.get(&row.id).is_some() && app.session.subscribed_threads.contains(&row.id);
        if !is_subscribed && open_thread_ids.contains(&row.id) {
            let viewed = is_viewed_thread_tab(app, &row.id, false);
            let prev = prev_statuses.get(&row.id).copied();
            if row.status == nuo_protocol::ThreadActivity::Running {
                app.session.unseen_outcomes.remove(&row.id);
            } else if !viewed && prev == Some(nuo_protocol::ThreadActivity::Running) {
                match row.status {
                    nuo_protocol::ThreadActivity::Idle => {
                        app.session.unseen_outcomes.insert(
                            row.id.clone(),
                            crate::shell::app::workspaces::UnseenOutcome::Succeeded,
                        );
                    }
                    nuo_protocol::ThreadActivity::Failed => {
                        app.session.unseen_outcomes.insert(
                            row.id.clone(),
                            crate::shell::app::workspaces::UnseenOutcome::Failed,
                        );
                    }
                    _ => {}
                }
            }
        }
    }
    app.session.host_sessions = rows;
    changed
}

fn apply_server_endpoints(
    app: &mut App,
    report: Result<nuo_protocol::ServerEndpointsReport, String>,
) -> bool {
    if let Ok(ref ok) = report {
        app.link.server_endpoints = Some(ok.clone());
    }
    let d = app
        .surfaces
        .surfaces
        .dlg_mut::<crate::shell::surfaces::PortShareDialog>();
    match report {
        Ok(report) => {
            d.port = report.tcp_port;
            d.active = report.tcp_active;
            d.local_path = report.local_endpoint.unwrap_or_default();
            d.notice = None;
            d.loaded = true;
        }
        Err(error) => {
            d.active = false;
            d.port = 0;
            d.local_path.clear();
            d.notice = Some(error);
        }
    }
    d.loading = false;
    true
}

fn apply_usage_stats(app: &mut App, report: nuo_protocol::usage_stats::UsageStatsReport) -> bool {
    app.telemetry.usage_stats = Some(report);
    app.telemetry.usage_loading = false;
    true
}

fn apply_provider_quotas(app: &mut App, snapshot: nuo_protocol::ProviderQuotaSnapshot) -> bool {
    for entry in &snapshot.entries {
        app.telemetry
            .connection_usages
            .insert(entry.name.clone(), entry.state.clone());
    }
    app.telemetry.provider_quotas = Some(snapshot);
    true
}

/// Record the disclosure once, then let only a fault raise a bubble.
fn apply_notice_disclosure(
    app: &mut App,
    rendered: crate::shell::app::notice_catalog::RenderedNotice,
) -> bool {
    // Residency is decided here, once, for every producer: the notice
    // is retained first (the log is the home), and only a fault
    // additionally raises a bubble. A producer therefore cannot show a
    // bubble without leaving a record — the defect that made a missed
    // two-second toast unrecoverable.
    app.record_notice(rendered);
    true
}

/// A dead link is not an exit: retain the reason, surface it, and let the
/// attach loop re-dial.
fn apply_link_lost(app: &mut App, loss: crate::transport::LinkLoss) -> bool {
    // a dead link is not an exit. The session is still hosted
    // on the server; only this client's reader stopped, so intents can
    // no longer be delivered — which is exactly what `link_down` already
    // renders. Retaining the reason is what makes the fault answerable
    // after a window that previously closed with no explanation at all.
    app.link.link_down = true;
    app.link.relink_requested = true;
    nuo_host::diagnostics::record_event(
        "client",
        "link_lost",
        &format!("session server link lost: {}", loss.detail()),
        None,
    );
    app.record_client_notice(crate::shell::app::notice_catalog::ClientNotice::LinkLost { loss });
    true
}

/// The OAuth add-flow handoff (formerly the `oauth_add_signal` cell and its
/// per-frame drain).
fn apply_oauth(app: &mut App, signal: crate::shell::app::OauthAddSignal) {
    use crate::shell::app::OauthAddSignal as Signal;
    match signal {
        Signal::Pending {
            url,
            user_code,
            message,
        } => {
            if app.provider_editor.awaiting_oauth_add {
                app.provider_editor.oauth_pending_url = url;
                app.provider_editor.oauth_pending_user_code = user_code;
                app.provider_editor.oauth_pending_message = message;
                app.provider_editor.oauth_pending_error = None;
                if !app
                    .surfaces
                    .surfaces
                    .contains_sheet(crate::shell::surfaces::SheetKind::OAuthPending)
                {
                    app.surfaces
                        .surfaces
                        .present_sheet(crate::shell::surfaces::SheetKind::OAuthPending);
                }
            }
        }
        Signal::Done => {
            if app.provider_editor.awaiting_oauth_add {
                app.open_oauth_instance_name_editor();
            }
        }
        Signal::Failed { message } => {
            if app.provider_editor.awaiting_oauth_add {
                app.provider_editor.oauth_pending_error = Some(message);
                if !app
                    .surfaces
                    .surfaces
                    .contains_sheet(crate::shell::surfaces::SheetKind::OAuthPending)
                {
                    app.surfaces
                        .surfaces
                        .present_sheet(crate::shell::surfaces::SheetKind::OAuthPending);
                }
            }
        }
    }
}

/// Hand a rejected slash-command draft back to the composer.
///
/// The Enter that submitted `/modles` consumed the buffer, and the dispatcher
/// answered `UnknownCommand`: nothing ran and nothing reached the model. Leaving
/// the box empty would make a one-letter typo cost a full retype, which is the
/// exact friction this path exists to remove.
///
/// Two rules keep the restore from fighting the user:
///
/// - Only an **empty** composer is filled. If the user has started typing the
///   next thing (or recalled a history row, or a modal borrowed the line), their
///   text wins and the rejected invocation is simply dropped — the transcript
///   row still shows exactly what was rejected.
/// - The caret lands at the end, ready for `Backspace`, and the completion
///   dismissal is latched exactly as a programmatic replacement would do, so the
///   popup does not flash open over the restored text.
pub(crate) fn restore_rejected_command_draft(app: &mut App, invocation: String) {
    if !app.composer.input.is_empty() {
        return;
    }
    app.composer.input = invocation;
    app.set_cursor_end();
    app.composer.suggestion_index = None;
    app.composer.completion_dismissed = true;
    app.refresh_backend_completion_request();
}

#[cfg(test)]
mod rejected_command_draft_tests {
    //! A mistyped `/command` must cost one edit, not a retype.
    //!
    //! The Enter that submits a command consumes the composer buffer, and the
    //! dispatcher answers an unrecognized name with
    //! `CommandResult::UnknownCommand`. Nothing ran and nothing reached the
    //! model, so the text still belongs to the user — the applier hands it back.
    use super::*;
    use crate::shell::tests::new_app_for_relay_tests;

    /// `[INV-CMD-03]` — a rejected command hands its draft back.
    #[test]
    fn rejected_command_returns_the_draft_to_the_composer() {
        let mut app = new_app_for_relay_tests();
        // The Enter already consumed the buffer, exactly as it would live.
        assert!(app.composer.input.is_empty());
        restore_rejected_command_draft(&mut app, "/modles".to_string());
        assert_eq!(app.composer.input, "/modles");
        assert_eq!(
            app.composer.cursor_position,
            app.composer.input.len(),
            "caret is retype-ready"
        );
        assert!(
            app.composer.completion_dismissed,
            "the popup must not flash over a restored draft"
        );
    }

    #[test]
    fn rejected_command_never_clobbers_text_the_user_already_typed() {
        let mut app = new_app_for_relay_tests();
        app.composer.input = "next question".to_string();
        app.composer.cursor_position = app.composer.input.len();
        restore_rejected_command_draft(&mut app, "/modles".to_string());
        assert_eq!(
            app.composer.input, "next question",
            "the user's newer draft wins; the rejection stays in the transcript and in ↑ history"
        );
    }
}

//! Session hydration, thread metadata and harness snapshot handling.

use nuo_protocol::{AgentResponse, RoundEvent};

use crate::shell::event_loop;
use crate::shell::transcript::{
    merge_timeline_rows, transcript_commands_from_ledger, transcript_interrupts_from_records,
    transcript_with_catalog,
};

use super::{E, M, TranslateFacts, TranslatorState};

impl TranslatorState {
    /// A replaced transcript has no pending round state. A catalog only
    /// survives a reset of its own thread and never migrates to a new id.
    fn reset_thread_projection(&mut self, previous_id: &str, session_id: &str, rebase: bool) {
        if previous_id != session_id {
            self.thread_generations.insert(previous_id.to_owned(), 0);
        }
        let generation = self
            .thread_generations
            .entry(session_id.to_owned())
            .or_default();
        *generation = generation.saturating_add(1);
        let previous = self.threads.remove(previous_id);
        let ts = self.thread_mut(session_id);
        if previous_id == session_id
            && let Some(previous) = previous
        {
            ts.tool_display = previous.tool_display;
        }
        ts.retry_progress = None;
        ts.reasoning_start = None;
        ts.needs_round_rebase = rebase;
    }

    /// Session/thread lifecycle: a switch or hydration replaces the visible
    /// transcript and rebases every thread-scoped client projection.
    pub(super) fn handle_thread_hydration(
        &mut self,
        resp: AgentResponse,
        facts: &TranslateFacts<'_>,
    ) {
        match resp {
            AgentResponse::ThreadSubscribed { thread_id, phase } => {
                let gen_entry = self
                    .thread_generations
                    .entry(thread_id.clone())
                    .or_insert(0);
                *gen_entry = gen_entry.saturating_add(1).max(1);
                if self.live_session.is_empty() {
                    self.live_session = thread_id.clone();
                }
                let _ = self.thread_mut(&thread_id);
                self.emit(M::ThreadSubscribed { thread_id, phase });
            }
            AgentResponse::ConversationCleared {
                previous_id,
                thread_id: session_id,
            } => {
                // `[INV-INSTANCE-03]`: retire `previous_id` (generation 0)
                // and advance `session_id`'s generation so trailing frames from the
                // left session are dropped.
                self.reset_thread_projection(&previous_id, &session_id, false);
                self.emit(M::Transcript {
                    thread_id: Some(session_id.clone()),
                    edit: event_loop::mutations::TranscriptEdit::Clear,
                });
                self.emit(M::SetRoundCount {
                    thread_id: Some(session_id.clone()),
                    round: 0,
                });
                self.emit(M::ClearContextTokens {
                    thread_id: Some(previous_id.clone()),
                });
                // `/new` minted a fresh thread and switched to it: rebase
                // **the tab that represented `previous_id`** — never "the
                // active tab" ( `[INV-TAB-13]`). The two can differ
                // whenever a thread switch raced this frame, and rebasing
                // the wrong one manufactures a tab pointing at a thread
                // that does not exist.
                self.emit(M::LiveSession {
                    previous_id,
                    next_id: session_id.clone(),
                });
                self.live_session = session_id.clone();
            }
            AgentResponse::ConversationReplaced {
                previous_id,
                thread_id: session_id,
                messages,
                commands,
                round_interrupts,
            } => {
                // see `ConversationCleared` — the replaced
                // buffer must never receive the superseded session's
                // trailing frames, nor inherit its per-round state.
                self.reset_thread_projection(&previous_id, &session_id, true);
                self.emit(M::ClearSwitchingSession);
                let catalog = self.thread_mut(&session_id).tool_display.clone();
                let mut rebuilt = transcript_with_catalog(messages, facts.tui_config, &catalog);
                rebuilt = merge_timeline_rows(
                    rebuilt,
                    transcript_commands_from_ledger(commands),
                    transcript_interrupts_from_records(round_interrupts),
                );
                self.emit(M::Transcript {
                    thread_id: Some(session_id.clone()),
                    edit: event_loop::mutations::TranscriptEdit::ReplaceAll { messages: rebuilt },
                });
                // The model-window revision changed; do not reuse an API
                // anchor from the previous thread/projection.
                self.emit(M::ClearContextTokens {
                    thread_id: Some(previous_id.clone()),
                });
                // Track the new id so thread-scoped client state follows,
                // and drop the previous thread's cached report. Addressed
                // by `previous_id`, exactly as `ConversationCleared` is
                // ( `[INV-TAB-13]`).
                self.emit(M::LiveSession {
                    previous_id,
                    next_id: session_id.clone(),
                });
                self.live_session = session_id;
            }
            AgentResponse::ThreadSnapshot(snapshot) => {
                nuo_protocol::pricing::set_declared_pricing(snapshot.pricing.clone());
                self.emit(M::ToolRecommendations {
                    thread_id: snapshot.thread_id.clone(),
                    entries: snapshot
                        .tool_display
                        .values()
                        .filter_map(|spec| spec.ui.clone())
                        .collect(),
                });
                let catalog = nuo_view::tools::ToolDisplayCatalog::from(snapshot.tool_display);
                let sid = snapshot.thread_id.clone();
                // a hydration frame names the session the
                // buffer now holds. It cannot be a superseded one, and it
                // repoints the live id that gates thread-scoped replies.
                let next_gen = self.thread_generations.entry(sid.clone()).or_insert(0);
                *next_gen = (*next_gen).max(1);
                {
                    let ts = self.thread_mut(&sid);
                    ts.tool_display = catalog.clone();
                    ts.provider = snapshot.provider.clone();
                    ts.model = snapshot.model.clone();
                    ts.effort = snapshot.effort.clone();
                    ts.thinking = snapshot.thinking;
                    ts.needs_round_rebase = true;
                }
                if self.live_session.is_empty() {
                    self.live_session = sid.clone();
                }
                // `[INV-ATTACH-04]`: this frame is the
                // authoritative hydration payload. Rebuild the whole
                // visible transcript from it (and the command ledger),
                // exactly like `ConversationReplaced`, but addressed to
                // the snapshot's own thread id.
                let mut rebuilt =
                    transcript_with_catalog(snapshot.messages, facts.tui_config, &catalog);
                rebuilt = merge_timeline_rows(
                    rebuilt,
                    transcript_commands_from_ledger(snapshot.commands),
                    transcript_interrupts_from_records(snapshot.round_interrupts),
                );
                self.emit(M::Transcript {
                    thread_id: Some(sid.clone()),
                    edit: event_loop::mutations::TranscriptEdit::ReplaceAll { messages: rebuilt },
                });
                self.emit(M::SetRoundCount {
                    thread_id: Some(sid.clone()),
                    round: snapshot.round_counter,
                });
                if let Some(picker) = snapshot.provider_picker {
                    self.emit(M::ProviderPicker(picker));
                }
                if let Some(keys) = snapshot.provider_keys {
                    self.emit(M::KeyStatus(keys.into_iter().collect()));
                }
                if let Some(ct) = snapshot.context_tokens {
                    self.emit(M::ContextTokens {
                        session_id: sid.clone(),
                        snapshot: ct,
                    });
                }
                if let Some(harness) = snapshot.harness_state {
                    let running = !harness.loop_status.is_idle();
                    self.chrome(
                        &sid,
                        event_loop::mutations::ChromeEdit::RoundLifecycle {
                            round_count: harness.round_counter,
                            running,
                            can_retry: harness.retry_pending && !running,
                        },
                    );
                    self.emit(M::Harness {
                        thread_id: Some(sid.clone()),
                        snapshot: harness,
                    });
                }
                if let Some(catalog) = snapshot.command_catalog {
                    self.emit(M::CommandCatalog(catalog));
                }
                self.emit(M::ProviderSwitched {
                    thread_id: Some(sid),
                    provider: snapshot.provider,
                    model: snapshot.model,
                    effort: snapshot.effort,
                    thinking: snapshot.thinking,
                });
            }
            _ => {}
        }
    }

    /// Thread-scoped queries and metadata (history, tree/detail views, token
    /// and usage reports, completions, phases).
    pub(super) fn handle_thread_metadata(
        &mut self,
        resp: AgentResponse,
        facts: &TranslateFacts<'_>,
    ) {
        match resp {
            AgentResponse::InputHistory(rows) => {
                self.emit(M::InputHistory(rows));
            }
            // Dashboard Archivist search hits. The TUI's
            // Archivist pane lands in a later stage; for now the
            // response is acknowledged (logged) so the wire stays
            // exhaustive without inventing premature UI state.
            AgentResponse::HistorySearch(hits) => {
                tracing::debug!(count = hits.len(), "history search hits");
            }
            AgentResponse::ThreadsOverview(sessions) => {
                self.emit(M::SessionsOverview(sessions));
            }
            AgentResponse::ThreadsExistence { missing_thread_ids } => {
                self.emit(M::ReconcileMissingDrafts(missing_thread_ids));
            }
            AgentResponse::ThreadDeleted { thread_id } => {
                self.emit(M::ForgetDeletedThreadDraft(thread_id));
            }
            AgentResponse::OpenThreadsPanel => {
                self.emit(M::OpenSessionsPanel);
            }
            AgentResponse::ThreadTreeSnapshot {
                thread_id: session_id,
                tree,
            } => {
                // A tree query is thread-scoped: reject a reply that
                // raced a primary-thread switch.
                if self.live_session == session_id {
                    self.emit(M::SessionTree(tree));
                }
            }
            AgentResponse::OpenTreePanel => {
                self.emit(M::OpenTreePanel);
            }
            AgentResponse::ThreadDetail(detail) => {
                self.emit(M::SessionDetail(detail));
            }
            AgentResponse::ConnectionDetail(detail) => {
                self.emit(M::ConnectionDetail(detail));
            }
            AgentResponse::TokenUsageReport {
                thread_id: session_id,
                report,
            } => {
                // Install the report only when it still belongs to the
                // thread the frontend is viewing — a reply that raced a
                // thread switch would populate the modal with the
                // previous thread's rows.
                if facts.viewed_session_id == session_id {
                    self.emit(M::TokenReport(Some(report)));
                }
            }
            AgentResponse::UsageStatsReport { report } => {
                // Thread-independent by design.
                self.emit(M::UsageStats(report));
            }
            AgentResponse::ContextPlan { thread_id, plan } => {
                // The plan is measured by one `Agent`, so it belongs to exactly
                // one thread: a reply that raced a switch would populate this
                // dialog with another thread's prompt.
                if facts.viewed_session_id == thread_id {
                    self.emit(M::ContextPlan(plan));
                }
            }
            AgentResponse::ComposerCompletions {
                request_id,
                text,
                cursor,
                items,
            } => {
                self.emit(M::CompletionSignal(
                    event_loop::mutations::CompletionSignal {
                        request_id,
                        input: text,
                        cursor,
                        items,
                    },
                ));
            }
            AgentResponse::ThreadContext(snapshot) => {
                self.emit(M::SessionContext(snapshot));
            }
            AgentResponse::ThreadPhase(update) => {
                self.emit(M::SessionPhase {
                    thread_id: Some(update.thread_id),
                    phase: update.phase,
                });
            }
            _ => {}
        }
    }

    /// Harness snapshots and the posture toggles they mirror.
    pub(super) fn handle_harness_event(&mut self, session_id: String, event: RoundEvent) {
        match event {
            RoundEvent::HarnessState(snapshot) => {
                {
                    let ts = self.thread_mut(&session_id);
                    ts.harness.loop_status = snapshot.loop_status;
                    ts.harness.round_counter = snapshot.round_counter;
                    ts.harness.room = snapshot.room.clone();
                    ts.harness.workspace_security = snapshot.workspace_security.clone();
                    if snapshot.room.is_none() {
                        ts.active_speaker = None;
                    }
                }
                let running = !snapshot.loop_status.is_idle();
                // View-scoped chrome: the authoritative
                // running/idle transition for this session.
                self.chrome(
                    &session_id,
                    event_loop::mutations::ChromeEdit::RoundLifecycle {
                        round_count: snapshot.round_counter,
                        running,
                        can_retry: snapshot.retry_pending && !running,
                    },
                );

                // The workspace-trust posture rides the harness snapshot into
                // the applier, which reconciles it *per thread*: a review is a
                // property of the workspace a tab is bound to, so a background
                // tab keeps owing its decision instead of losing it.
                if !running {
                    // The dispatch cycle is complete: any
                    // command component still Pending will
                    // never receive its reply on this pass
                    // mark Cancelled.
                    self.transcript(&session_id, E::CancelPendingCommands);
                }
                if !running && self.thread_mut(&session_id).needs_round_rebase {
                    // A session switch replaced the transcript
                    // before its authoritative idle snapshot
                    // arrived: rebase the reconstructed tail
                    // exactly once, now that the persisted
                    // round counter is known.
                    self.transcript(
                        &session_id,
                        E::RebaseRounds {
                            round_counter: snapshot.round_counter,
                        },
                    );
                    self.thread_mut(&session_id).needs_round_rebase = false;
                }
                self.emit(M::Harness {
                    thread_id: Some(session_id.clone()),
                    snapshot: snapshot.clone(),
                });

                // A harness state change is always a round
                // boundary. If the previous round ended
                // mid-reasoning, `StreamReasoningEnd` never
                // arrives; freeze the orphaned trace so the
                // spinner stops.
                let duration_ms = self
                    .thread_mut(&session_id)
                    .reasoning_start
                    .take()
                    .map(|started| started.elapsed().as_millis() as u64);
                if !running {
                    self.thread_mut(&session_id).retry_progress = None;
                }
                self.transcript(&session_id, E::FinalizeOrphanedReasoning { duration_ms });
            }
            RoundEvent::TodosUpdated(_) => {}
            RoundEvent::UnattendedChanged(enabled) => {
                self.thread_mut(&session_id).harness.unattended = enabled;
                self.emit(M::HarnessUnattended {
                    thread_id: Some(session_id),
                    enabled,
                });
            }
            RoundEvent::ConfinementChanged(confined) => {
                self.thread_mut(&session_id).harness.confined = confined;
                self.emit(M::HarnessConfined {
                    thread_id: Some(session_id),
                    confined,
                });
            }
            _ => {}
        }
    }
}

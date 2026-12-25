//! Round, stream and steer event handling.

use nuo_protocol::Role;
use nuo_protocol::RoundEvent;
use nuo_view::model::document::{TranscriptMessage, UserMessageOrigin};
use nuo_view::phase::Phase;

use crate::shell::{event_loop, stream_discard_edit, transcript_turn};

use super::{E, M, TranslatorState, TurnCtx, now_ms};

impl TranslatorState {
    /// **the buffer holds exactly one session.**
    /// `ConversationCleared` / `ConversationReplaced` replace it, and a
    /// superseded round keeps unwinding afterwards — `cancel_current` signals
    /// a token, it does not join the task — so its terminal frames can land
    /// *after* the switch. Applying them would append stale rows to the new
    /// transcript (a result with no matching row becomes a fallback insert).
    /// Drop every frame addressed to a session this buffer has switched away
    /// from.
    pub(super) fn handle_round(&mut self, session_id: String, scope: nuo_protocol::RoundScope) {
        if self.thread_generations.get(&session_id).copied() == Some(0) {
            return;
        }
        let (event, turn_context) = match scope {
            nuo_protocol::RoundScope::Turn { context, event } => (event, Some(context)),
            nuo_protocol::RoundScope::Session { event } => (event, None),
        };
        // A turn-scoped event always carries its context; a
        // session-scoped event cannot claim one. There is no
        // per-session position map left to consult.
        let turn_position =
            turn_context.map(|context| (context.round, transcript_turn(context.turn)));
        let turn_sent_at = turn_context.map(|context| context.sent_at_ms);
        let ctx = TurnCtx {
            turn_context,
            turn_position,
            turn_sent_at,
        };
        self.handle_round_event(session_id, event, ctx);
    }

    /// Route one round event to its family handler.
    pub(super) fn handle_round_event(
        &mut self,
        session_id: String,
        event: RoundEvent,
        ctx: TurnCtx,
    ) {
        match event {
            RoundEvent::ContextTokens(_)
            | RoundEvent::TurnPerformance(_)
            | RoundEvent::RoundCompleted(_)
            | RoundEvent::RoundInterrupted(_)
            | RoundEvent::Text(_)
            | RoundEvent::Activity(_)
            | RoundEvent::SpeakerStarted { .. }
            | RoundEvent::TurnStarted
            | RoundEvent::StreamStart
            | RoundEvent::StreamDelta(_)
            | RoundEvent::StreamEnd(_)
            | RoundEvent::StreamDiscard
            | RoundEvent::UnsentInput { .. }
            | RoundEvent::StreamReasoningDelta(_)
            | RoundEvent::StreamReasoningEnd(_)
            | RoundEvent::Compacted { .. } => {
                self.handle_stream_round_event(session_id, event, ctx)
            }
            RoundEvent::SteerAdmitted(_)
            | RoundEvent::SteerUnavailable { .. }
            | RoundEvent::FollowUpQueued { .. }
            | RoundEvent::QueueUpdated { .. }
            | RoundEvent::SteerCancelled { .. }
            | RoundEvent::SteerCancelFailed { .. }
            | RoundEvent::FollowUpStarted(_) => self.handle_steer_event(session_id, event, ctx),
            RoundEvent::ToolCallStarted { .. }
            | RoundEvent::ToolInputProgress { .. }
            | RoundEvent::ToolCallsRetracted { .. }
            | RoundEvent::ToolCall { .. }
            | RoundEvent::ToolPreview { .. }
            | RoundEvent::ToolResult { .. }
            | RoundEvent::ToolCancelled { .. }
            | RoundEvent::ToolStream { .. } => self.handle_tool_event(session_id, event, ctx),
            RoundEvent::SubagentStep { .. }
            | RoundEvent::PermissionRequest(_)
            | RoundEvent::UserQuestionRequest(_)
            | RoundEvent::StdinRequest(_) => self.handle_interaction_event(session_id, event),
            RoundEvent::CommandResult { .. } => self.handle_command_event(session_id, event),
            RoundEvent::Notice(_) | RoundEvent::Error(_) => {
                self.handle_notice_event(session_id, event)
            }
            RoundEvent::HarnessState(_)
            | RoundEvent::TodosUpdated(_)
            | RoundEvent::UnattendedChanged(_)
            | RoundEvent::ConfinementChanged(_) => self.handle_harness_event(session_id, event),
            RoundEvent::RetryScheduled { .. } => self.handle_retry_event(session_id, event),
            RoundEvent::BackgroundJobStarted(_)
            | RoundEvent::BackgroundJobProgress { .. }
            | RoundEvent::BackgroundJobReady { .. }
            | RoundEvent::BackgroundJobCompleted(_) => {
                self.handle_background_job_event(session_id, event)
            }
        }
    }

    /// Round/stream lifecycle: phase facts, stream deltas, and round
    /// outcomes.
    pub(super) fn handle_stream_round_event(
        &mut self,
        session_id: String,
        event: RoundEvent,
        ctx: TurnCtx,
    ) {
        match event {
            RoundEvent::ContextTokens(snapshot) => {
                self.emit(M::ContextTokens {
                    session_id: session_id.clone(),
                    snapshot,
                });
            }
            RoundEvent::TurnPerformance(performance) => {
                self.chrome(
                    &session_id,
                    event_loop::mutations::ChromeEdit::TurnPerformance(Box::new(performance)),
                );
            }
            RoundEvent::RoundCompleted(summary) => {
                // The retry episode is over; retire any transient state,
                // retain the authoritative round summary for `/trace`, and
                // publish the terminal success outcome for background tabs.
                let ts = self.thread_mut(&session_id);
                ts.retry_progress = None;
                ts.active_speaker = None;
                self.chrome(
                    &session_id,
                    event_loop::mutations::ChromeEdit::RoundCompleted(summary),
                );
                self.transcript(&session_id, E::RetractPendingToolSteps);
            }
            RoundEvent::RoundInterrupted(record) => {
                let last_fault = self
                    .thread_mut(&session_id)
                    .retry_progress
                    .as_ref()
                    .and_then(|progress| progress.faults().last().cloned());
                let record = match (record.detail, last_fault) {
                    (None, Some(fault)) => nuo_protocol::RoundInterrupt {
                        detail: Some(nuo_view::model::notice_text::display_text(&fault)),
                        ..record
                    },
                    (detail, _) => nuo_protocol::RoundInterrupt { detail, ..record },
                };
                let ts = self.thread_mut(&session_id);
                ts.retry_progress = None;
                ts.active_speaker = None;
                let chrome_edit = match record.reason {
                    nuo_protocol::RoundInterruptReason::Error
                    | nuo_protocol::RoundInterruptReason::Terminated => {
                        event_loop::mutations::ChromeEdit::RoundFailed
                    }
                    nuo_protocol::RoundInterruptReason::User
                    | nuo_protocol::RoundInterruptReason::Superseded => {
                        event_loop::mutations::ChromeEdit::RoundEnded
                    }
                };
                self.chrome(&session_id, chrome_edit);

                self.transcript(&session_id, E::RetractPendingToolSteps);
                self.transcript(&session_id, E::Interrupted { record });
            }
            RoundEvent::Text(t) => {
                self.thread_mut(&session_id).retry_progress = None;
                let (provider, model) = self.attribution_for(&session_id);
                let effort = self.thread_effort_for(&session_id);
                let (speaker_id, speaker_name) = self.active_speaker_for(&session_id);
                let mut message = TranscriptMessage::new(Role::Assistant, t)
                    .with_attribution(provider, model)
                    .with_effort(effort)
                    .with_speaker(speaker_id, speaker_name)
                    .with_sent_at_ms(ctx.turn_sent_at.unwrap_or_else(now_ms));
                if let Some((round, turn)) = ctx.turn_position {
                    message.round = Some(round);
                    message.turn = Some(turn);
                }
                self.transcript(
                    &session_id,
                    E::Append {
                        class: nuo_protocol::EventClass::Dialogue,
                        message,
                    },
                );

                let phase = if self.thread_mut(&session_id).harness.loop_status.is_idle() {
                    None
                } else {
                    Some(Phase::Answering)
                };
                self.chrome(
                    &session_id,
                    event_loop::mutations::ChromeEdit::PhaseOnly(phase),
                );
            }
            RoundEvent::Activity(status) => {
                if !self.thread_mut(&session_id).harness.loop_status.is_idle() {
                    let folded = Phase::classify(&status);
                    self.chrome(
                        &session_id,
                        event_loop::mutations::ChromeEdit::ActivityFolded(folded),
                    );
                }
            }
            RoundEvent::SpeakerStarted {
                agent_id,
                agent_name,
            } => {
                self.thread_mut(&session_id).active_speaker = Some((agent_id, agent_name));
            }
            RoundEvent::TurnStarted => {
                let Some(context) = ctx.turn_context else {
                    return;
                };
                let round = context.round;
                let turn = transcript_turn(context.turn);
                self.transcript(&session_id, E::StampTurnPrompt { round });

                self.chrome(
                    &session_id,
                    event_loop::mutations::ChromeEdit::TurnStarted { round, turn },
                );
            }
            RoundEvent::StreamStart => {
                self.transcript(&session_id, E::BeginStream);
                self.chrome(
                    &session_id,
                    event_loop::mutations::ChromeEdit::StreamStarted,
                );
            }
            RoundEvent::StreamDelta(delta) => {
                // Visible-text deltas outrank the reasoning phase.
                self.chrome(
                    &session_id,
                    event_loop::mutations::ChromeEdit::PhaseOnly(Some(Phase::Answering)),
                );
                let Some(context) = ctx.turn_context else {
                    return;
                };
                let position = Some((context.round, transcript_turn(context.turn)));
                let sent_at_ms = context.sent_at_ms;
                let round = position.map(|(round, _)| round);
                let turn = position.map(|(_, turn)| turn);
                let (provider, model) = self.attribution_for(&session_id);
                let effort = self.thread_effort_for(&session_id);
                let (speaker_id, speaker_name) = self.active_speaker_for(&session_id);
                let mut created = TranscriptMessage::new(Role::Assistant, delta.clone())
                    .with_attribution(provider, model)
                    .with_effort(effort)
                    .with_speaker(speaker_id, speaker_name)
                    .with_sent_at_ms(sent_at_ms);
                if let Some((r, t)) = position {
                    created.round = Some(r);
                    created.turn = Some(t);
                }
                self.transcript(
                    &session_id,
                    E::StreamTextDelta {
                        round,
                        turn,
                        delta,
                        created: Some(created),
                        clear_retry: false,
                    },
                );
            }
            RoundEvent::StreamEnd(final_content) => {
                self.chrome(
                    &session_id,
                    event_loop::mutations::ChromeEdit::PhaseOnly(Some(Phase::Finalizing)),
                );

                self.thread_mut(&session_id).retry_progress = None;
                let Some(context) = ctx.turn_context else {
                    return;
                };
                let position = Some((context.round, transcript_turn(context.turn)));
                let sent_at_ms = context.sent_at_ms;
                let round = position.map(|(round, _)| round);
                let turn = position.map(|(_, turn)| turn);
                let created = if !final_content.is_empty() {
                    let (provider, model) = self.attribution_for(&session_id);
                    let effort = self.thread_effort_for(&session_id);
                    let (speaker_id, speaker_name) = self.active_speaker_for(&session_id);
                    let mut message =
                        TranscriptMessage::new(Role::Assistant, final_content.clone())
                            .with_attribution(provider, model)
                            .with_effort(effort)
                            .with_speaker(speaker_id, speaker_name)
                            .with_sent_at_ms(sent_at_ms);
                    if let Some((r, t)) = position {
                        message.round = Some(r);
                        message.turn = Some(t);
                    }
                    Some(message)
                } else {
                    None
                };
                self.transcript(
                    &session_id,
                    E::StreamTextFinalize {
                        round,
                        turn,
                        content: final_content,
                        created,
                    },
                );
            }
            RoundEvent::StreamDiscard => {
                self.thread_mut(&session_id).retry_progress = None;
                let Some(context) = ctx.turn_context else {
                    return;
                };
                self.transcript(
                    &session_id,
                    stream_discard_edit(context.round, context.turn),
                );
            }
            RoundEvent::UnsentInput { .. } => {
                self.thread_mut(&session_id).retry_progress = None;
                self.transcript(&session_id, E::CancelLastUserPrompt);
                self.chrome(&session_id, event_loop::mutations::ChromeEdit::RoundEnded);
            }
            RoundEvent::StreamReasoningDelta(delta) => {
                self.chrome(
                    &session_id,
                    event_loop::mutations::ChromeEdit::PhaseOnly(Some(Phase::Reasoning)),
                );
                let (provider, model) = self.attribution_for(&session_id);
                let hidden_chain = !nuo_protocol::model_by_id(&model)
                    .map(|m| m.thinking.chain_disclosed())
                    .unwrap_or(true);
                if hidden_chain {
                    return;
                }
                let Some(context) = ctx.turn_context else {
                    return;
                };
                let position = Some((context.round, transcript_turn(context.turn)));
                let sent_at_ms = context.sent_at_ms;
                let round = position.map(|(round, _)| round);
                let turn = position.map(|(_, turn)| turn);
                let effort = self.thread_effort_for(&session_id);
                let (speaker_id, speaker_name) = self.active_speaker_for(&session_id);
                let mut created = TranscriptMessage::reasoning(delta.clone())
                    .with_attribution(provider, model)
                    .with_effort(effort)
                    .with_speaker(speaker_id, speaker_name)
                    .with_sent_at_ms(sent_at_ms);
                if let Some((r, t)) = position {
                    created.round = Some(r);
                    created.turn = Some(t);
                }
                self.transcript(
                    &session_id,
                    E::ReasoningDelta {
                        round,
                        turn,
                        delta,
                        created: Some(created),
                    },
                );
                self.thread_mut(&session_id).reasoning_start = Some(std::time::Instant::now());
            }
            RoundEvent::StreamReasoningEnd(content) => {
                let duration_ms = self
                    .thread_mut(&session_id)
                    .reasoning_start
                    .take()
                    .map(|started| started.elapsed().as_millis() as u64);
                let Some(context) = ctx.turn_context else {
                    return;
                };
                let position = Some((context.round, transcript_turn(context.turn)));
                self.transcript(
                    &session_id,
                    E::ReasoningFinalize {
                        round: position.map(|(round, _)| round),
                        turn: position.map(|(_, turn)| turn),
                        content,
                        duration_ms,
                    },
                );
            }
            RoundEvent::Compacted {
                archived_messages,
                window_tokens_before,
                window_tokens_after,
                summary,
                tracked_files,
            } => {
                let message = TranscriptMessage::compacted_card(
                    archived_messages,
                    window_tokens_before,
                    window_tokens_after,
                    summary,
                    tracked_files,
                )
                .with_sent_at_ms(now_ms());
                self.transcript(
                    &session_id,
                    E::Append {
                        class: nuo_protocol::EventClass::TurnOutcome,
                        message,
                    },
                );
            }
            _ => {}
        }
    }

    /// Steering, follow-up queue and unsent-input events.
    pub(super) fn handle_steer_event(
        &mut self,
        session_id: String,
        event: RoundEvent,
        ctx: TurnCtx,
    ) {
        match event {
            RoundEvent::SteerUnavailable { input_id } => {
                // Steer is ephemeral to the active round. It MUST NOT silently mutate
                // into a next-round follow-up item. Remove the optimistic entry from transcript
                // and restore the text directly to the composer draft.
                self.emit(M::SteerMissed {
                    session_id,
                    input_id,
                });
            }
            RoundEvent::SteerAdmitted(input) => {
                let input_id = input.id.clone();
                let visible = input
                    .display_text
                    .clone()
                    .unwrap_or_else(|| input.text.clone());
                // admission is the materialization
                // point, and the buffer tail is the turn seam
                // (the harness persisted the steer after the
                // finished turn; the next turn's components
                // have not arrived). The message is APPENDED —
                // never head-inserted, which would put a
                // round-N steer above round 1.
                //
                // Position: the steer is *consumed* by the turn
                // that is about to start, and the event carries
                // that turn's context directly. The round is
                // unchanged (a steer never opens a round).
                let mut admitted = TranscriptMessage::new(Role::User, visible);
                admitted.insert_id = Some(input_id.clone());
                admitted.sent_at_ms = input.sent_at_ms;
                admitted.origin = UserMessageOrigin::Steer;
                let Some(context) = ctx.turn_context else {
                    return;
                };
                admitted.round = Some(context.round);
                admitted.turn = Some(transcript_turn(context.turn));
                // In-round provenance: the renderer draws it as
                // a one-body-row interjection.
                admitted = admitted
                    .with_origin_tags(vec![nuo_view::model::document::SteerOriginTag::InRound]);
                self.transcript(&session_id, E::InsertAdmittedSeam { message: admitted });
                self.emit(M::DispatchRemoved {
                    session_id,
                    input_id,
                });
            }
            RoundEvent::SteerCancelled { input_id } => {
                // The pending steer was cancelled before
                // admission (its only legal fate beside
                // SteerAdmitted, per the protocol's
                // linearization contract). Restore the text to
                // the composer and drop the outbox row; the
                // transcript never held it.
                self.emit(M::SteerCancelledRestored {
                    session_id,
                    input_id,
                });
            }
            RoundEvent::SteerCancelFailed { input_id } => {
                // Cancellation lost the race with admission (or
                // the id was unknown): the protocol guarantees
                // that `SteerAdmitted` / `SteerUnavailable`
                // still follows and is authoritative.
                //
                // What must be repaired here is the client-side
                // intent recorded by a deletion: the suppress
                // flag exists so a *deleted* steer cannot
                // resurrect into the composer. If the cancel
                // failed, the steer is going to land after all,
                // so keeping the flag would silently swallow a
                // future recall for this id. Clear it and say
                // what happened — a deletion that lost the race
                // must not be a silent surprise.
                self.emit(M::SteerCancelFailedCleared {
                    session_id,
                    input_id,
                });
            }
            RoundEvent::FollowUpQueued { input_id } => {
                // The server admitted the follow-up into its
                // queue: the optimistic entry settles back to
                // Waiting (the queue bar keeps showing it).
                self.emit(M::DispatchQueued {
                    session_id: session_id.clone(),
                    input_id,
                });
            }
            RoundEvent::QueueUpdated { items, paused } => {
                // The authoritative queue snapshot (
                // M4): full-replace projection.
                self.emit(M::QueueSnapshot {
                    session_id: session_id.clone(),
                    items,
                    paused,
                });
            }
            RoundEvent::FollowUpStarted(input) => {
                let input_id = input.id.clone();
                let visible = input
                    .display_text
                    .clone()
                    .unwrap_or_else(|| input.text.clone());
                // a follow-up opens a *fresh round*, so
                // its admission is the same materialization
                // point as a steer's — one transcript fact,
                // appended at the seam the harness persisted it
                // at. The former `SettleInserted` path settled an
                // optimistic in-thread row that no longer exists
                // (follow-ups live in the outbox until now), so
                // both admission kinds share one edit.
                let mut admitted = TranscriptMessage::new(Role::User, visible);
                admitted.insert_id = Some(input_id.clone());
                admitted.sent_at_ms = input.sent_at_ms;
                admitted.origin = UserMessageOrigin::FollowUp;
                // A follow-up opens its own round, so it keeps
                // full round-panel weight.
                admitted = admitted.with_origin_tags(vec![
                    nuo_view::model::document::SteerOriginTag::RoundOpening,
                ]);
                self.transcript(&session_id, E::InsertAdmittedSeam { message: admitted });
                self.emit(M::DispatchRemoved {
                    session_id,
                    input_id,
                });
            }
            _ => {}
        }
    }
}

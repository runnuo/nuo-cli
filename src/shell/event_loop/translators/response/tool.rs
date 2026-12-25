//! Tool call lifecycle event handling.

use nuo_protocol::RoundEvent;
use nuo_view::model::document::TranscriptMessage;
use nuo_view::phase::{Phase, ToolVerb};

use crate::shell::{event_loop, transcript_turn};

use super::{E, TranslatorState, TurnCtx};

impl TranslatorState {
    /// Tool call lifecycle: announcement, argument stream, dispatch, preview,
    /// result, cancellation and output stream.
    pub(super) fn handle_tool_event(
        &mut self,
        session_id: String,
        event: RoundEvent,
        ctx: TurnCtx,
    ) {
        match event {
            RoundEvent::ToolCallStarted { id, name } => {
                // / the call is named but its
                // arguments are still streaming. Show a running
                // step and move the phase to the tool verb now,
                // instead of leaving the bar on the misleading
                // `answering` phase for the whole argument stream.
                // The step carries the call id the later
                // `ToolCall` will carry, so the applier merges
                // instead of inserting a second row.
                let catalog = self.thread_mut(&session_id).tool_display.clone();
                let verb = ToolVerb::from_category(
                    catalog.get(&name).and_then(|spec| spec.category.as_deref()),
                );
                self.chrome(
                    &session_id,
                    event_loop::mutations::ChromeEdit::PhaseOnly(Some(Phase::Tool(verb))),
                );
                let (provider, model) = self.attribution_for(&session_id);
                let effort = self.thread_effort_for(&session_id);
                let (speaker_id, speaker_name) = self.active_speaker_for(&session_id);
                let Some(context) = ctx.turn_context else {
                    return;
                };
                let position = Some((context.round, transcript_turn(context.turn)));
                let sent_at_ms = context.sent_at_ms;
                let mut message = TranscriptMessage::tool_step_announced(id, name)
                    .with_tool_catalog(&catalog)
                    .with_attribution(provider, model)
                    .with_effort(effort)
                    .with_speaker(speaker_id, speaker_name)
                    // A tool-only turn has no text or thinking to own
                    // the band header: this announced step does. It
                    // carries the turn's send time so the live band
                    // shows `HH:MM` exactly as the resumed one does.
                    .with_sent_at_ms(sent_at_ms);
                if let Some((round, turn)) = position {
                    message = message.with_round(round).with_turn(turn);
                }
                self.transcript(&session_id, E::ToolStepUpsert { message });
            }
            RoundEvent::ToolInputProgress {
                id,
                bytes,
                arguments,
            } => {
                // / progress tick and streaming arguments.
                self.transcript(
                    &session_id,
                    E::ToolInputProgress {
                        id,
                        bytes,
                        arguments,
                    },
                );
            }
            RoundEvent::ToolCallsRetracted { ids } => {
                // The attempt that announced these calls died
                // before dispatch. Drop the provisional rows;
                // they never described a call, so a terminal
                // "cancelled" row would be a lie.
                self.transcript(&session_id, E::ToolCallsRetracted { ids });
            }
            RoundEvent::ToolCall {
                id,
                name,
                arguments,
            } => {
                let catalog = self.thread_mut(&session_id).tool_display.clone();
                let verb = ToolVerb::from_category(
                    catalog.get(&name).and_then(|spec| spec.category.as_deref()),
                );
                self.chrome(
                    &session_id,
                    event_loop::mutations::ChromeEdit::PhaseOnly(Some(Phase::Tool(verb))),
                );

                let (provider, model) = self.attribution_for(&session_id);
                let effort = self.thread_effort_for(&session_id);
                let (speaker_id, speaker_name) = self.active_speaker_for(&session_id);
                self.thread_mut(&session_id).retry_progress = None;
                let Some(context) = ctx.turn_context else {
                    return;
                };
                let position = Some((context.round, transcript_turn(context.turn)));
                let sent_at_ms = context.sent_at_ms;
                // The turn's time, not this call's: it is the same
                // value the announced step (and every sibling
                // component) carries, so advancing an announcement
                // into a dispatch cannot change the band header.
                // the dispatch fact carries the same id
                // the announcement did. The applier merges it into
                // that row (or inserts it when the provider never
                // announced, or the attempt was retracted).
                let mut message = TranscriptMessage::tool_step(id, name, arguments)
                    .with_tool_catalog(&catalog)
                    .with_attribution(provider, model)
                    .with_effort(effort)
                    .with_speaker(speaker_id, speaker_name)
                    .with_sent_at_ms(sent_at_ms);
                if let Some((round, turn)) = position {
                    message = message.with_round(round).with_turn(turn);
                }
                self.transcript(&session_id, E::ToolStepUpsert { message });
            }
            RoundEvent::ToolPreview { id, preview, .. } => {
                // the preview arrives strictly after the
                // `ToolCall` that created this step, so matching by
                // dispatch id finds it. No phase change and no
                // responding toggle: nothing is running yet, and the
                // card simply gains its diff.
                self.transcript(&session_id, E::ToolPreview { id, preview });
            }
            RoundEvent::ToolResult {
                id,
                name,
                output,
                structured,
                duration_ms,
            } => {
                self.chrome(
                    &session_id,
                    event_loop::mutations::ChromeEdit::PhaseOnly(Some(Phase::Preparing)),
                );
                let (provider, model) = self.attribution_for(&session_id);
                let Some(context) = ctx.turn_context else {
                    return;
                };
                let position = Some((context.round, transcript_turn(context.turn)));
                // Populate only the missing row metadata. The applier moves
                // the result into the actual row once, including on restore.
                let mut fallback = TranscriptMessage::tool_step(id.clone(), name, "{}")
                    .with_tool_catalog(&self.thread_mut(&session_id).tool_display)
                    .with_attribution(provider, model);
                if let Some((round, turn)) = position {
                    fallback.round = Some(round);
                    fallback.turn = Some(turn);
                }
                self.transcript(
                    &session_id,
                    E::ToolResult {
                        id,
                        output,
                        structured,
                        duration_ms,
                        fallback,
                    },
                );
            }
            RoundEvent::ToolCancelled { id, .. } => {
                // An in-flight call was aborted: flip it (and any
                // nested subagent children) to Cancelled.
                let Some(context) = ctx.turn_context else {
                    return;
                };
                let position = Some((context.round, transcript_turn(context.turn)));
                let mut fallback = TranscriptMessage::tool_step(id.clone(), "tool", "{}");
                if let Some((round, turn)) = position {
                    fallback.round = Some(round);
                    fallback.turn = Some(turn);
                }
                fallback.cancel_tool_step(&id);
                fallback.set_tool_step_expanded(false);
                self.transcript(
                    &session_id,
                    E::ToolCancel {
                        id,
                        fallback: Some(fallback),
                    },
                );
            }
            RoundEvent::ToolStream { id, stream } => {
                self.transcript(&session_id, E::ToolStream { id, stream });
            }
            _ => {}
        }
    }
}

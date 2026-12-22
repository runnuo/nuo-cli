//! Apply transcript edits and invalidate only the affected layout caches.
use super::{App, restore_rejected_command_draft};
use crate::shell::event_loop::mutations::TranscriptEdit;
use nuo_protocol::Role;
use nuo_view::model::document::{MessageKind, TranscriptMessage};

/// Height-cache bookkeeping deferred until the document borrow is dropped.
enum PostEdit {
    None,
    Invalidate(u64),
    ClearCache,
}

/// the **only** tool-step resolver. A call is addressed by its call
/// id; an id identifies one row, so there is no tie-break to get wrong.
///
/// `rfind` is the conservative spelling of that fact: if a duplicate ever
/// reached the buffer by another route, the live row is the most recent one.
fn find_tool_step_mut<'a>(
    messages: &'a mut [TranscriptMessage],
    call_id: &str,
) -> Option<&'a mut TranscriptMessage> {
    messages
        .iter_mut()
        .rfind(|message| message.tool_step_call_id() == Some(call_id))
}

/// Execute one transcript edit against the target [`ThreadInstance`].
///
/// Foreground and background threads take the exact same code path via
/// `app.threads.resolve_mut(thread_id)`. An unknown `thread_id` (never explicitly
/// registered) is dropped rather than implicitly materialised (`[INV-INSTANCE-03]`).
pub(crate) fn apply_transcript_for(
    app: &mut App,
    thread_id: Option<&str>,
    edit: TranscriptEdit,
) -> bool {
    let tui_config = app.session.tui_config.clone();
    let mut apply = TranscriptApply::new(tui_config);
    let (Some(inst), is_fg) = app.threads.resolve_mut(thread_id) else {
        return false;
    };
    // Only initialize new rows. A later fragment must never undo a manual toggle.
    let restore_from = match &edit {
        TranscriptEdit::ReasoningDelta { .. } => Some(inst.messages.len()),
        TranscriptEdit::ReplaceAll { .. } | TranscriptEdit::RebaseRounds { .. } => Some(0),
        _ => None,
    };
    apply_transcript_edit(&mut inst.messages, edit, &mut apply);
    if let Some(start) = restore_from
        && start < inst.messages.len()
    {
        let id = thread_id
            .filter(|id| !id.is_empty())
            .unwrap_or(&inst.key.id);
        app.surfaces
            .thoughts
            .restore(id, &mut inst.messages[start..]);
        if start == 0 {
            apply.clear_cache();
        }
    }
    match apply.post {
        PostEdit::None => {}
        PostEdit::Invalidate(id) => {
            inst.layout_height_cache
                .invalidate_messages(std::iter::once(id));
        }
        PostEdit::ClearCache => inst.layout_height_cache.clear(),
    }
    if apply.changed {
        inst.transcript_changed_pending = true;
    }
    if is_fg {
        if let Some(rejected) = apply.rejected_invocation {
            restore_rejected_command_draft(app, rejected);
        }
        apply.changed
    } else {
        false
    }
}

/// The turn position and send time an edit's payload *would* join, captured
/// before the document borrow. A freshly created component that arrives
/// unstamped adopts its turn's time ([`TranscriptMessage::adopt_sent_at_ms`]),
/// so a header can never lose its only temporal fact to a forgotten builder
/// call — the invariant is repaired here rather than trusted at every arm.
fn turn_time_adoption(
    messages: &[TranscriptMessage],
    round: Option<u64>,
    turn: Option<u64>,
) -> Option<u64> {
    let (round, turn) = (round?, turn?);
    messages
        .iter()
        .rev()
        .filter(|message| message.turn_position() == Some((round, turn)))
        .find_map(|message| message.sent_at_ms)
}

/// Per-edit bookkeeping accumulated while the document is mutably borrowed.
struct TranscriptApply {
    tui_config: nuo_view::tui_config::TuiConfig,
    post: PostEdit,
    changed: bool,
    /// A command name the dispatcher did not recognize. Its draft was consumed
    /// by the Enter that submitted it, and nothing was sent to the model, so
    /// the text is handed back to the composer after the document borrow ends
    /// (see [`restore_rejected_command_draft`]) — a typo must cost one edit,
    /// not a retype.
    rejected_invocation: Option<String>,
}

impl TranscriptApply {
    fn new(tui_config: nuo_view::tui_config::TuiConfig) -> Self {
        Self {
            tui_config,
            post: PostEdit::None,
            changed: true,
            rejected_invocation: None,
        }
    }

    fn invalidate(&mut self, id: u64) {
        self.post = PostEdit::Invalidate(id);
    }

    fn clear_cache(&mut self) {
        self.post = PostEdit::ClearCache;
    }

    fn mark_unchanged(&mut self) {
        self.changed = false;
    }
}

/// Dispatch one transcript edit to its named mutation handler.
fn apply_transcript_edit(
    messages: &mut Vec<TranscriptMessage>,
    edit: TranscriptEdit,
    apply: &mut TranscriptApply,
) {
    match edit {
        // ---- Streaming text -------------------------------------------------
        TranscriptEdit::BeginStream => apply_begin_stream(messages),
        TranscriptEdit::StreamTextDelta {
            round,
            turn,
            delta,
            created,
            clear_retry,
        } => {
            let _ = clear_retry; // the translator bundles the retry reset as its own mutation
            apply_stream_text_delta(messages, round, turn, delta, created, apply);
        }
        TranscriptEdit::StreamTextFinalize {
            round,
            turn,
            content,
            created,
        } => apply_stream_text_finalize(messages, round, turn, content, created, apply),
        TranscriptEdit::StreamDiscard { round, turn } => {
            apply_stream_discard(messages, round, turn, apply);
        }

        // ---- Reasoning ------------------------------------------------------
        TranscriptEdit::ReasoningDelta {
            round,
            turn,
            delta,
            created,
        } => apply_reasoning_delta(messages, round, turn, delta, created, &apply.tui_config),
        TranscriptEdit::ReasoningFinalize {
            round,
            turn,
            content,
            duration_ms,
        } => apply_reasoning_finalize(messages, round, turn, content, duration_ms, apply),
        TranscriptEdit::FinalizeOrphanedReasoning { duration_ms } => {
            crate::shell::finalize_streaming_reasoning(messages, duration_ms);
        }

        // ---- Tool steps -----------------------------------------------------
        TranscriptEdit::ToolStepUpsert { message } => {
            apply_tool_step_upsert(messages, message, apply);
        }
        TranscriptEdit::ToolCallsRetracted { ids } => {
            apply_tool_calls_retracted(messages, ids, apply);
        }
        TranscriptEdit::RetractPendingToolSteps => {
            apply_retract_pending_tool_steps(messages, apply);
        }
        TranscriptEdit::ToolPreview { id, preview } => {
            apply_tool_preview(messages, id, preview, apply);
        }
        TranscriptEdit::ToolInputProgress {
            id,
            bytes,
            arguments,
        } => apply_tool_input_progress(messages, id, bytes, arguments, apply),
        TranscriptEdit::ToolResult {
            id,
            name,
            output,
            structured,
            duration_ms,
            fallback,
        } => apply_tool_result(
            messages,
            id,
            name,
            output,
            structured,
            duration_ms,
            fallback,
            apply,
        ),
        TranscriptEdit::ToolCancel { id, fallback } => {
            apply_tool_cancel(messages, id, fallback, apply);
        }
        TranscriptEdit::ToolStream { id, stream } => {
            apply_tool_stream(messages, id, stream, apply);
        }
        TranscriptEdit::SubagentEvent {
            parent_call_id,
            event,
        } => apply_subagent_event(messages, parent_call_id, event, apply),

        // ---- Turn / command projections ------------------------------------
        TranscriptEdit::InsertAdmittedSeam { message } => {
            // [INV-STEER-02]: an admitted steer lands at the turn
            // seam, which is the buffer tail at admission time (the harness
            // persisted it after the finished turn, and the next turn's
            // components have not arrived yet). Appending reproduces the
            // durable order; head insertion would put a round-N steer above
            // round 1 in any thread with history.
            messages.push(message);
        }
        TranscriptEdit::SettleCommandResult {
            invocation,
            result,
            fallback,
        } => apply_settle_command_result(messages, invocation, result, fallback, apply),
        TranscriptEdit::Interrupted { record } => apply_interrupted(messages, record),
        TranscriptEdit::CancelLastUserPrompt => apply_cancel_last_user_prompt(messages),
        TranscriptEdit::Append { class, message } => apply_append(messages, class, message),
        TranscriptEdit::WithdrawStagedCommand {
            invocation,
            restore_draft,
        } => apply_withdraw_staged_command(messages, invocation, restore_draft, apply),
        TranscriptEdit::CancelPendingCommands => apply_cancel_pending_commands(messages),
        TranscriptEdit::RebaseRounds { round_counter } => {
            crate::shell::rebase_transcript_rounds(messages, round_counter);
        }
        TranscriptEdit::StampTurnPrompt { round } => apply_stamp_turn_prompt(messages, round),

        // ---- Structural replacement ----------------------------------------
        TranscriptEdit::ReplaceAll { messages: rebuilt } => {
            *messages = rebuilt;
            apply.clear_cache();
        }
        TranscriptEdit::Clear => {
            messages.clear();
            apply.clear_cache();
        }
    }
}

fn apply_begin_stream(messages: &mut [TranscriptMessage]) {
    crate::shell::begin_stream(messages);
}

fn apply_stream_text_delta(
    messages: &mut Vec<TranscriptMessage>,
    round: Option<u64>,
    turn: Option<u64>,
    delta: String,
    created: Option<TranscriptMessage>,
    apply: &mut TranscriptApply,
) {
    match crate::shell::append_stream_text_delta(messages, round, turn, &delta) {
        Some(id) => apply.invalidate(id),
        None => {
            if let Some(mut message) = created {
                message.adopt_sent_at_ms(turn_time_adoption(messages, round, turn));
                messages.push(message);
            }
        }
    }
}

fn apply_stream_text_finalize(
    messages: &mut Vec<TranscriptMessage>,
    round: Option<u64>,
    turn: Option<u64>,
    content: String,
    created: Option<TranscriptMessage>,
    apply: &mut TranscriptApply,
) {
    let target = messages.iter_mut().rfind(|message| {
        message.role == Role::Assistant
            && matches!(&message.kind, MessageKind::Text)
            && message.round == round
            && message.turn == turn
    });
    match target {
        Some(message) => {
            message.raw = content;
            message.reparse();
            let id = message.id;
            apply.invalidate(id);
        }
        None => {
            // Defensive fallback for providers that deliver only
            // a final payload with no preceding deltas.
            if let Some(mut message) = created {
                message.adopt_sent_at_ms(turn_time_adoption(messages, round, turn));
                messages.push(message);
            }
        }
    }
}

fn apply_stream_discard(
    messages: &mut Vec<TranscriptMessage>,
    round: u64,
    turn: u64,
    apply: &mut TranscriptApply,
) {
    // A discarded attempt can leave **more than one** provisional
    // row behind: a thinking trace, the finalized copy of that
    // trace, and the answer text that was still streaming when the
    // transport died. A retry reuses the same `(round, turn)`, so
    // every row this attempt streamed has to go — otherwise the
    // next attempt's deltas append into the failed attempt's row
    // (`append_reasoning_delta` matches on position alone) and two
    // attempts fuse into one block, e.g.
    // "attempt one reasoningattempt two reasoning".
    //
    // Only a *trailing* run of this attempt's provisional rows is
    // swept. Once the attempt has committed dialogue — a dispatched
    // tool step, a notice, a command result — it is no longer
    // discardable, and truncating beneath that row would reorder
    // history.
    //
    // A tool step whose arguments are still ingesting counts as
    // provisional, not committed: it cannot become a call, the
    // harness has already retracted it by id (`[INV-TOOL-ID-05]`),
    // and the `RetryScheduled` sweep deletes it a moment later
    // anyway. It must not shield the answer text beneath it — the
    // discard is emitted *before* that retry.
    //
    // The position is carried by the edit, so there is no
    // "unaddressed discard" case to guard against: the state is not
    // representable.
    let mut cut = messages.len();
    while cut > 0 {
        let message = &messages[cut - 1];
        let owned = message.round == Some(round) && message.turn == Some(turn);
        let provisional = message.role == Role::Assistant
            || message.is_reasoning()
            || message.is_pending_tool_step();
        if owned && provisional {
            cut -= 1;
        } else {
            break;
        }
    }
    if cut == messages.len() {
        apply.mark_unchanged();
    } else {
        messages.truncate(cut);
        // Rows moved, so every cached height below the cut is stale.
        apply.clear_cache();
    }
}

fn apply_reasoning_delta(
    messages: &mut Vec<TranscriptMessage>,
    round: Option<u64>,
    turn: Option<u64>,
    delta: String,
    created: Option<TranscriptMessage>,
    config: &nuo_view::tui_config::TuiConfig,
) {
    // Reasoning traces carry no height-cache entry while
    // streaming; their deltas need no invalidation.
    match crate::shell::append_reasoning_delta(messages, round, turn, &delta) {
        Some(_) => {}
        None => {
            if let Some(mut message) = created {
                message.set_reasoning_expanded(nuo_view::tui_config::reasoning_default_expanded(
                    config,
                ));
                message.adopt_sent_at_ms(turn_time_adoption(messages, round, turn));
                messages.push(message);
            }
        }
    }
}

fn apply_reasoning_finalize(
    messages: &mut [TranscriptMessage],
    round: Option<u64>,
    turn: Option<u64>,
    content: String,
    duration_ms: Option<u64>,
    apply: &mut TranscriptApply,
) {
    let target = messages.iter_mut().rfind(|message| {
        message.is_reasoning_streaming() && message.round == round && message.turn == turn
    });
    if let Some(last) = target {
        last.raw = content.clone();
        last.reparse();
        if let MessageKind::Reasoning {
            content: current,
            duration_ms: d,
            ..
        } = &mut last.kind
        {
            *current = content;
            if d.is_none() {
                *d = Some(duration_ms.unwrap_or(0));
            }
        }
        let id = last.id;
        apply.invalidate(id);
    }
}

fn apply_tool_step_upsert(
    messages: &mut Vec<TranscriptMessage>,
    mut message: TranscriptMessage,
    apply: &mut TranscriptApply,
) {
    // one id, one row. Resolve first, merge if present,
    // insert if not. Applying the same fact twice is a no-op, which
    // is what makes a duplicated or replayed frame harmless.
    let (round, turn) = (message.round, message.turn);
    message.adopt_sent_at_ms(turn_time_adoption(messages, round, turn));
    let name = message.tool_step_name().unwrap_or_default().to_string();
    if let Some(status) = message.tool_step_status() {
        let default =
            crate::shell::step_interaction::default_tool_expanded(status, &name, &apply.tui_config);
        message.set_tool_step_expanded(default);
    }
    let call_id = message.tool_step_call_id().unwrap_or_default().to_string();
    match find_tool_step_mut(messages, &call_id) {
        Some(existing) => {
            if existing.merge_tool_step(&message) {
                // The lifecycle may have advanced, and the
                // lifecycle-aware disclosure default follows it.
                if let Some(status) = existing.tool_step_status() {
                    let default = crate::shell::step_interaction::default_tool_expanded(
                        status,
                        &name,
                        &apply.tui_config,
                    );
                    existing.set_tool_step_expanded(default);
                }
                apply.invalidate(existing.id);
            } else {
                apply.mark_unchanged();
            }
        }
        // A just-pushed message has no cached height to evict.
        None => messages.push(message),
    }
}

fn apply_tool_calls_retracted(
    messages: &mut Vec<TranscriptMessage>,
    ids: Vec<String>,
    apply: &mut TranscriptApply,
) {
    if ids.is_empty() {
        apply.mark_unchanged();
    } else {
        let ids: std::collections::HashSet<String> = ids.into_iter().collect();
        let before = messages.len();
        // Only a provisional row is retractable. A call that
        // dispatched is real, even if the retraction crossed it in
        // flight (`[INV-TOOL-ID-04]`).
        messages.retain(|message| {
            !message
                .tool_step_call_id()
                .is_some_and(|id| ids.contains(id))
                || !message.is_pending_tool_step()
        });
        if messages.len() == before {
            apply.mark_unchanged();
        } else {
            apply.clear_cache();
        }
    }
}

fn apply_retract_pending_tool_steps(
    messages: &mut Vec<TranscriptMessage>,
    apply: &mut TranscriptApply,
) {
    // `[INV-TOOL-ID-05]`: a round that is not running cannot be
    // ingesting a call. Ids are not needed, so this sweep is correct
    // even in a listener that was spawned by a relink.
    let before = messages.len();
    messages.retain(|message| !message.is_pending_tool_step());
    if messages.len() == before {
        apply.mark_unchanged();
    } else {
        apply.clear_cache();
    }
}

fn apply_tool_preview(
    messages: &mut [TranscriptMessage],
    id: String,
    preview: nuo_protocol::PreviewResult,
    apply: &mut TranscriptApply,
) {
    // Match by call id: the announcement (or the up-front `ToolCall`
    // for a whole-argument provider) already created the step.
    if let Some(message) = find_tool_step_mut(messages, &id) {
        if message.set_tool_preview(&id, preview) {
            apply.invalidate(message.id);
        } else {
            apply.mark_unchanged();
        }
    } else {
        apply.mark_unchanged();
    }
}

fn apply_tool_input_progress(
    messages: &mut [TranscriptMessage],
    id: String,
    bytes: usize,
    arguments: Option<String>,
    apply: &mut TranscriptApply,
) {
    match find_tool_step_mut(messages, &id) {
        Some(step) => {
            let mut moved = step.set_tool_input_bytes(bytes);
            if let Some(args) = arguments
                && step.set_tool_streaming_arguments(args)
            {
                moved = true;
            }
            if moved {
                apply.invalidate(step.id);
            } else {
                apply.mark_unchanged();
            }
        }
        None => apply.mark_unchanged(),
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_tool_result(
    messages: &mut Vec<TranscriptMessage>,
    id: String,
    name: String,
    output: String,
    structured: nuo_protocol::ToolOutput,
    duration_ms: u64,
    fallback: Option<TranscriptMessage>,
    apply: &mut TranscriptApply,
) {
    let view_default_expanded = matches!(
        &structured,
        nuo_protocol::ToolOutput::View { view, .. } if view.default_expanded
    );
    // Newest-first: an id identifies one row, and `rfind` is the
    // same "live row wins" convention every other tool arm uses.
    let mut finished: Option<u64> = None;
    for existing in messages.iter_mut().rev() {
        if existing.finish_tool_step(&id, output.clone(), structured.clone(), duration_ms) {
            if let Some(status) = existing.tool_step_status() {
                let default = view_default_expanded
                    || crate::shell::step_interaction::default_tool_expanded(
                        status,
                        &name,
                        &apply.tui_config,
                    );
                existing.set_tool_step_expanded(default);
            }
            finished = Some(existing.id);
            break;
        }
    }
    match finished {
        Some(id) => apply.invalidate(id),
        None => {
            if let Some(mut message) = fallback {
                if let Some(status) = message.tool_step_status() {
                    let default = view_default_expanded
                        || crate::shell::step_interaction::default_tool_expanded(
                            status,
                            &name,
                            &apply.tui_config,
                        );
                    message.set_tool_step_expanded(default);
                }
                messages.push(message);
            } else {
                apply.mark_unchanged();
            }
        }
    }
}

#[allow(clippy::ptr_arg)]
fn apply_tool_cancel(
    messages: &mut Vec<TranscriptMessage>,
    id: String,
    fallback: Option<TranscriptMessage>,
    apply: &mut TranscriptApply,
) {
    let mut cancelled_id: Option<u64> = None;
    for message in messages.iter_mut().rev() {
        if message.cancel_tool_step(&id) {
            message.set_tool_step_expanded(false);
            cancelled_id = Some(message.id);
            break;
        }
    }
    match cancelled_id {
        Some(id) => apply.invalidate(id),
        None => {
            if let Some(message) = fallback {
                messages.push(message);
            } else {
                apply.mark_unchanged();
            }
        }
    }
}

fn apply_tool_stream(
    messages: &mut [TranscriptMessage],
    id: String,
    stream: nuo_protocol::ToolStream,
    apply: &mut TranscriptApply,
) {
    if !messages
        .iter_mut()
        .rev()
        .any(|message| message.push_tool_stream(&id, &stream))
    {
        apply.mark_unchanged();
    }
}

fn apply_subagent_event(
    messages: &mut [TranscriptMessage],
    parent_call_id: String,
    event: nuo_protocol::SubagentEvent,
    apply: &mut TranscriptApply,
) {
    if !messages
        .iter_mut()
        .rev()
        .find(|message| message.tool_step_call_id() == Some(parent_call_id.as_str()))
        .is_some_and(|message| message.push_subagent_event(&event, &apply.tui_config))
    {
        apply.mark_unchanged();
    }
}

fn apply_settle_command_result(
    messages: &mut Vec<TranscriptMessage>,
    invocation: String,
    result: nuo_protocol::CommandResult,
    fallback: Option<TranscriptMessage>,
    apply: &mut TranscriptApply,
) {
    let invocation = invocation.trim().to_string();
    // A rejected command name is the one command result that gives
    // the user something back: nothing was dispatched, so the draft
    // is still theirs. Hold it for the post-borrow restore below.
    if let nuo_protocol::CommandResult::UnknownCommand { .. } = &result {
        apply.rejected_invocation = Some(invocation.clone());
    }
    let mut settled_id: Option<u64> = None;
    if let Some(message) = messages.iter_mut().rev().find(|message| {
        message.is_command_result()
            && message.raw == invocation
            && message.command_result_phase()
                == Some(nuo_view::model::document::CommandPhase::Pending)
    }) {
        message.settle_command_result(result.clone());
        settled_id = Some(message.id);
    }
    match settled_id {
        Some(id) => apply.invalidate(id),
        None => {
            if let Some(message) = fallback {
                messages.push(message);
            }
        }
    }
}

fn apply_interrupted(messages: &mut Vec<TranscriptMessage>, record: nuo_protocol::RoundInterrupt) {
    // The interrupt used to *rewrite* the trailing provider-retry
    // entry into a permanent notice here — a second responsibility
    // hidden inside a variant named `Interrupted`, bypassing the
    // `Append` admission gate and turning a transport payload into
    // a conversation message. The retry owns no transcript row any
    // more, so there is nothing to rewrite: the round-interrupt
    // anchor below is the single record of the stop, and the last
    // fault rides its one-line detail (the producer puts it there).
    let at_ms = record.at_ms;
    if let Some(user_msg) = messages.iter_mut().rev().find(|m| {
        m.role == Role::User
            && (m.is_sending()
                || (record.round.is_some() && m.round == record.round)
                || (record.round.is_none() && m.round.is_none()))
    }) {
        if user_msg.round.is_none() && record.round.is_some() {
            user_msg.round = record.round;
        }
        user_msg.cancel_prompt();
    }
    messages.push(TranscriptMessage::round_interrupted(record).with_sent_at_ms(at_ms));
}

fn apply_cancel_last_user_prompt(messages: &mut [TranscriptMessage]) {
    if let Some(user_msg) = messages.iter_mut().rev().find(|m| m.role == Role::User) {
        user_msg.cancel_prompt();
    }
}

fn apply_append(
    messages: &mut Vec<TranscriptMessage>,
    class: nuo_protocol::EventClass,
    message: TranscriptMessage,
) {
    // The single admission gate. A row whose class is not dialogue
    // or turn structure is refused here rather than silently
    // becoming part of the conversation: operations belong to the
    // durable ledger, telemetry to chrome, and receipts/notices to
    // a surface layer (`nuo_view::model::layer`).
    if class.admits_dialogue() || class.admits_anchor() {
        messages.push(message);
    } else {
        tracing::debug!(
            ?class,
            "refused transcript admission for a non-dialogue event class"
        );
    }
}

fn apply_withdraw_staged_command(
    messages: &mut Vec<TranscriptMessage>,
    invocation: String,
    restore_draft: bool,
    apply: &mut TranscriptApply,
) {
    // Drop the staged optimistic row: the server's event declared the
    // reply a reading or failure, so no thread row will ever settle it. Removing
    // it HERE — rather than leaving it for `CancelPendingCommands` to
    // mark `Cancelled` — is what keeps the thread's contents identical
    // whether or not the catalog had arrived before dispatch.
    let invocation = invocation.trim().to_string();
    if restore_draft {
        apply.rejected_invocation = Some(invocation.clone());
    }
    let before = messages.len();
    messages.retain(|message| {
        !(message.raw == invocation
            && message.command_result_phase()
                == Some(nuo_view::model::document::CommandPhase::Pending))
    });
    if messages.len() != before {
        // Every following row shifted a line; the layout cache is keyed
        // by message id, so a wholesale clear is the honest answer.
        apply.clear_cache();
    }
}

fn apply_cancel_pending_commands(messages: &mut [TranscriptMessage]) {
    for message in messages.iter_mut() {
        message.cancel_pending_command();
    }
}

fn apply_stamp_turn_prompt(messages: &mut [TranscriptMessage], round: u64) {
    // The composer cannot know the authoritative round until
    // admission; stamp its latest unpositioned driving prompt.
    if let Some(prompt) = messages.iter_mut().rev().find(|message| {
        message.role == Role::User
            && (message.origin == nuo_view::model::document::UserMessageOrigin::Chat
                || message.origin == nuo_view::model::document::UserMessageOrigin::FollowUp)
            && (message.round.is_none() || message.is_sending())
    }) {
        prompt.round = Some(round);
        prompt.settle_delivered();
    }
}

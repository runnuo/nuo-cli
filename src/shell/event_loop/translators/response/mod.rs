//! Response translator: turns the wire `AgentResponse` stream into
//! [`AppMutation`]s.
//!
//! Translation is a **pure, synchronous state machine** owned by the event
//! loop. It holds only per-connection protocol-fold state (the current
//! attribution, the per-thread harness cache, the live session id, generation
//! bookkeeping) and appends `AppMutation`s to its outbox. The loop drains the
//! outbox and applies it in the same pass, so there is no task boundary, no
//! channel, and no cross-task wakeup protocol: the single-writer invariant is
//! structural rather than enforced by a queue.
//!
//! Everything the translator needs to know about the *application* (which
//! session the user is viewing, whether the OAuth add-flow modal is open)
//! arrives as [`TranslateFacts`], read from `App` at translation time by the
//! loop — the loop is the only `App` reader, so these facts need no mirror.

use nuo_protocol::{AgentResponse, LoopStatus};

use crate::shell::event_loop;

/// Translator-side alias for the mutation type.
type M = event_loop::mutations::AppMutation;
/// Translator-side alias for the transcript edit type.
type E = event_loop::mutations::TranscriptEdit;

mod command;
mod interaction;
mod notice;
mod provider;
mod round;
mod session;
mod tool;

#[cfg(test)]
mod tests;

/// The application facts the loop hands to the translator at translation
/// time. The loop reads `App` for these (it is the sole `App` owner), so they
/// are always the current values — never a frame-stale mirror.
pub(crate) struct TranslateFacts<'a> {
    /// Restore and live results must use the same current client settings.
    pub(crate) tui_config: &'a nuo_view::tui_config::TuiConfig,
    /// The session the user is viewing right now. On-demand replies are
    /// scoped against it so a reply that raced a session switch cannot
    /// populate the wrong modal.
    pub(crate) viewed_session_id: &'a str,
    /// Whether the OAuth add-flow modal is open: it already shows the pending
    /// connect URL, so only the reconnect flow also discloses it in the
    /// transcript.
    pub(crate) awaiting_oauth_add: bool,
}

/// The initial per-connection translation facts.
///
/// A supervisor-handled link starts [`TranslatorInit::default`]: the server's
/// own frames (`ThreadSnapshot`, `ProviderSwitched`, …) supply the facts, and
/// the translator starts empty exactly as the old per-connection translator
/// task did. The unsupervised attach path seeds the provider/model/round count
/// it already knows from the subscribe handshake.
#[derive(Default)]
pub(crate) struct TranslatorInit {
    pub(crate) provider: String,
    pub(crate) model: String,
    pub(crate) round_count: u64,
    pub(crate) live_session: String,
}

/// Per-thread translator state so multiple subscribed threads can stream
/// concurrently over one multiplexed connection without cross-contamination
/// ( `[INV-MUX-03]`).
struct ThreadTranslatorState {
    tool_display: nuo_view::tools::ToolDisplayCatalog,
    needs_round_rebase: bool,
    provider: String,
    model: String,
    effort: Option<String>,
    thinking: Option<bool>,
    harness: nuo_protocol::HarnessSnapshot,
    active_speaker: Option<(String, String)>,
    retry_progress: Option<nuo_view::retry::RetryProgress>,
    reasoning_start: Option<std::time::Instant>,
}

impl ThreadTranslatorState {
    fn new(provider: String, model: String, round_counter: u64) -> Self {
        Self {
            tool_display: Default::default(),
            needs_round_rebase: false,
            provider,
            model,
            effort: None,
            thinking: None,
            harness: nuo_protocol::HarnessSnapshot {
                loop_status: LoopStatus::Idle,
                round_counter,
                unattended: false,
                confined: true,
                workspace_security: nuo_protocol::WorkspaceSecuritySnapshot::default(),
                retry_pending: false,
                role: None,
                agent_name: None,
                room: None,
                workspace: None,
            },
            active_speaker: None,
            retry_progress: None,
            reasoning_start: None,
        }
    }
}

/// Long-lived per-connection translator state, owned by the event loop.
pub(crate) struct TranslatorState {
    /// Fallback attribution for global/un-scoped responses.
    current_provider: String,
    current_model: String,
    current_effort: Option<String>,
    current_thinking: Option<bool>,
    /// Per-thread translation state keyed by `thread_id`.
    threads: std::collections::HashMap<String, ThreadTranslatorState>,
    /// The live primary session id: the translator updates it on
    /// `/new` / `/session open` / `/resume` / `/fork` and scopes
    /// session-addressed replies (the tree snapshot) against it.
    live_session: String,
    /// `[INV-INSTANCE-03]`: per-thread active generation (`0` = retired
    /// by an in-place re-key, `>= 1` = active). Replaces `SessionGate`.
    thread_generations: std::collections::HashMap<String, u64>,
    /// Mutations produced by the current frame, drained by the loop and
    /// applied in the same pass.
    outbox: Vec<M>,
}

/// Turn position and send time carried by a turn-scoped round event.
#[derive(Clone, Copy)]
struct TurnCtx {
    turn_context: Option<nuo_protocol::TurnContext>,
    turn_position: Option<(u64, u64)>,
    turn_sent_at: Option<u64>,
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

impl TranslatorState {
    pub(crate) fn new(init: TranslatorInit) -> Self {
        let mut threads = std::collections::HashMap::new();
        if !init.live_session.is_empty() {
            threads.insert(
                init.live_session.clone(),
                ThreadTranslatorState::new(
                    init.provider.clone(),
                    init.model.clone(),
                    init.round_count,
                ),
            );
        }
        Self {
            current_provider: init.provider,
            current_model: init.model,
            current_effort: None,
            current_thinking: None,
            threads,
            live_session: init.live_session,
            thread_generations: std::collections::HashMap::new(),
            outbox: Vec::new(),
        }
    }

    /// Take everything produced since the last drain, preserving order.
    pub(crate) fn take_outbox(&mut self) -> Vec<M> {
        std::mem::take(&mut self.outbox)
    }

    /// Record one mutation for the loop to apply in this pass.
    fn emit(&mut self, mutation: M) {
        self.outbox.push(mutation);
    }

    fn thread_mut(&mut self, thread_id: &str) -> &mut ThreadTranslatorState {
        let default_provider = self.current_provider.clone();
        let default_model = self.current_model.clone();
        self.threads
            .entry(thread_id.to_string())
            .or_insert_with(|| ThreadTranslatorState::new(default_provider, default_model, 0))
    }

    /// Attribution from the per-thread translator mirror (falling back to global).
    fn attribution_for(&self, thread_id: &str) -> (String, String) {
        if let Some(ts) = self.threads.get(thread_id)
            && (!ts.provider.is_empty() || !ts.model.is_empty())
        {
            return (ts.provider.clone(), ts.model.clone());
        }
        (self.current_provider.clone(), self.current_model.clone())
    }

    /// Effort derivation from the per-thread translator mirror (
    /// `[INV-THREAD-TUNING-03]`). Never falls back to the global picker table.
    fn thread_effort_for(&self, thread_id: &str) -> Option<String> {
        if let Some(ts) = self.threads.get(thread_id) {
            return ts.effort.clone();
        }
        self.current_effort.clone()
    }

    /// Active multi-agent Room speaker attribution for `thread_id`, if any.
    fn active_speaker_for(&self, thread_id: &str) -> (Option<String>, Option<String>) {
        if let Some(ts) = self.threads.get(thread_id)
            && let Some((id, name)) = &ts.active_speaker
        {
            return (Some(id.clone()), Some(name.clone()));
        }
        (None, None)
    }

    fn transcript(&mut self, thread_id: &str, edit: E) {
        self.emit(M::Transcript {
            thread_id: Some(thread_id.to_string()),
            edit,
        });
    }

    fn chrome(&mut self, thread_id: &str, edit: event_loop::mutations::ChromeEdit) {
        self.emit(M::ChromeEdit {
            thread_id: Some(thread_id.to_string()),
            edit,
        });
    }

    /// Route one wire response to its event-family handler.
    pub(crate) fn handle(&mut self, resp: AgentResponse, facts: &TranslateFacts<'_>) {
        match resp {
            AgentResponse::Round { thread_id, scope } => self.handle_round(thread_id, scope),
            AgentResponse::ConversationCleared { .. }
            | AgentResponse::ConversationReplaced { .. }
            | AgentResponse::ThreadSnapshot(_)
            | AgentResponse::ThreadSubscribed { .. } => self.handle_thread_hydration(resp, facts),
            AgentResponse::InputHistory(_)
            | AgentResponse::HistorySearch(_)
            | AgentResponse::ThreadsOverview(_)
            | AgentResponse::ThreadsExistence { .. }
            | AgentResponse::ThreadDeleted { .. }
            | AgentResponse::OpenThreadsPanel
            | AgentResponse::ThreadTreeSnapshot { .. }
            | AgentResponse::OpenTreePanel
            | AgentResponse::ThreadDetail(_)
            | AgentResponse::ConnectionDetail(_)
            | AgentResponse::TokenUsageReport { .. }
            | AgentResponse::ContextPlan { .. }
            | AgentResponse::UsageStatsReport { .. }
            | AgentResponse::ComposerCompletions { .. }
            | AgentResponse::ThreadContext(_)
            | AgentResponse::ThreadPhase(_) => self.handle_thread_metadata(resp, facts),
            AgentResponse::RouteSettings { .. }
            | AgentResponse::PermissionsCleared
            | AgentResponse::ProviderKeys(_)
            | AgentResponse::ProviderPicker(_)
            | AgentResponse::ProviderSwitched { .. }
            | AgentResponse::ProviderQuotas(_)
            | AgentResponse::ConnectStatus(_)
            | AgentResponse::StateDelta(_) => self.handle_provider_state(resp, facts),
            // Wire 50 reserves these replies. Local preferences have no wire owner.
            AgentResponse::TuiLayoutUpdated(_) | AgentResponse::TuiColorSchemeUpdated { .. } => {}
            AgentResponse::Error(_)
            | AgentResponse::PluginConfigSnapshot(_)
            | AgentResponse::PluginConfigUpdated(_)
            | AgentResponse::CopyToClipboard { .. }
            | AgentResponse::Exit => self.handle_notice_and_client_ops(resp),
        }
    }
}

//! Partitioned `App` state.
//!
//! Each group owns one concern; `App` is a composition of these groups
use super::*;

/// `session` state (client-wide session coordination; per-thread fields live on
/// [`crate::shell::app::workspaces::ThreadInstance`] `[INV-INSTANCE-01]`).
pub struct SessionState {
    /// Thread IDs currently subscribed on this multiplexed connection
    /// ( `[INV-MUX-01]`).
    pub subscribed_threads: std::collections::HashSet<String>,
    /// The **live primary session id** (M1).
    pub live_session_id: String,
    /// The id of the session the TUI is currently viewing.
    pub current_session_id: String,
    /// Durability-health banner state (D4).
    pub persistence_health: Option<nuo_protocol::monitor::PersistenceHealth>,
    /// Server-attested global lifecycle phase ( `[INV-SRVPHASE-01]`).
    pub server_phase: nuo_protocol::ServerPhase,
    /// Instant when `server_phase` last transitioned (used for 120ms anti-flicker hysteresis).
    pub server_phase_since: std::time::Instant,
    /// Instant when foreground `session_phase` last transitioned (120ms hysteresis).
    pub thread_phase_since: std::time::Instant,
    /// Deferred initial thread subscription queued while connecting or while the
    /// server is still in `ServerPhase::Initializing` ( `[INV-SRVPHASE-02]`,
    /// `[INV-SRVPHASE-09]`). Cleared only once the server confirms
    /// `Wire::Subscribed` / `Wire::Pick` or issues a terminal refusal.
    pub pending_initial_subscribe: Option<(nuo_protocol::ThreadTarget, Option<std::path::PathBuf>)>,
    /// Whether `pending_initial_subscribe` has already been dispatched on the
    /// current connection and is awaiting server acknowledgement. Reset on
    /// `LinkEstablished` and on retryable `ERR_SERVER_NOT_READY` refusals so
    /// mid-flight server restarts never strand the client in `Preparing`.
    pub initial_subscribe_in_flight: bool,
    /// Launch options preserved for picker fallback (`PickRequired` / `ERR_SESSION_GONE`).
    pub initial_init_options: nuo_protocol::ThreadInitOptions,
    /// Caller project scope remembered across reconnects and picker fallbacks.
    pub project_scope: Option<std::path::PathBuf>,
    /// The short id of the thread a live switch is loading, painted as "resuming thread …".
    ///
    /// Written by the one resume path (`actions::sessions::switch_to_thread`, which serves
    /// both the threads picker and `/threads <id>`); cleared by the phase hook when the
    /// target reaches `Ready`, by the attach-failure path, and on a drain. deleted
    /// the composer spelling that used to be its only writer, which would have left this a
    /// paint branch nothing could reach.
    pub switching_session: Option<String>,
    /// The empty foreground thread a "start fresh" trigger is about to replace.
    ///
    /// says an empty thread is *recycled*, not left behind, and
    /// moved that rule out of the server: `thread.start_fresh` no longer has a slash spelling
    /// and the server no longer offers a bare "reset in place" (its one survivor is
    /// `/role <id> --new`, where the fresh thread is a consequence of re-staffing), so the
    /// client owns both halves. It
    /// cannot delete the empty thread before the replacement exists — a subscribe that the
    /// server refuses would then leave the operator with no thread at all — so the id is
    /// parked here and consumed by `apply_thread_subscribed`.
    pub replace_empty_thread: Option<String>,
    /// The Blank Tab id waiting to be replaced in-place by the next incoming
    /// `Wire::Subscribed` thread (browser New Tab navigation semantics).
    pub replace_blank_tab: Option<u64>,
    /// Pending `/room create …` command staged when launching a fresh thread
    /// from a saved multi-agent Room conversation mode. Moved to
    /// [`Self::pending_room_commands`] once `Wire::Subscribed` assigns a thread id.
    pub pending_room_create: Option<String>,
    /// Per-thread `/room create …` commands awaiting `ThreadPhase::Ready`
    /// before dispatching on that thread's duplex.
    pub pending_room_commands: std::collections::HashMap<String, String>,
    /// Persisted record of the last conversation mode (agent/role, room,
    /// posture, and whether it requires a workspace).
    pub last_conversation: crate::shell::last_conversation::LastConversationStore,
    /// Sessions whose last interactive round is currently running.
    pub running_sessions: std::collections::HashSet<String>,
    /// Unseen terminal outcomes (`Succeeded` / `Failed`) recorded when a thread
    /// finishes or fails while it is not the actively viewed tab. Single source
    /// of truth covering both subscribed resident threads and cold/unsubscribed
    /// tabs observed via `host_sessions`; cleared automatically when the user
    /// views the thread or starts a new round on it.
    pub unseen_outcomes:
        std::collections::HashMap<String, crate::shell::app::workspaces::UnseenOutcome>,
    /// Sessions whose outbox pause is on.
    pub queue_blocked_sessions: std::collections::HashSet<String>,
    /// Rows shown in the threads picker (`/threads` or `nuo attach`).
    pub sessions_overview: Vec<nuo_protocol::ThreadOverview>,
    /// Live monitor snapshot for the thread fleet orchestrator dashboard.
    pub host_sessions: Vec<nuo_protocol::MonitoredThread>,
    /// The session whose outbox the Queue view auto-paused on entry.
    pub(crate) queue_exit_session: Option<(String, QueuePauseOrigin)>,
    /// Full detail for the thread under the info sub-view cursor.
    pub session_detail: Option<nuo_protocol::ThreadDetail>,
    /// Client-side SWR cache of thread details keyed by thread id.
    pub session_details: std::collections::HashMap<String, nuo_protocol::ThreadDetail>,
    /// The effective TUI config.
    pub tui_config: nuo_view::tui_config::TuiConfig,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct TranscriptSearchState {
    pub active: bool,
    pub query: String,
    /// Indices into `ThreadInstance::messages` that match `query`.
    pub matches: Vec<usize>,
    /// Index into `matches` for the currently focused match.
    pub current: usize,
}

/// Terminal-scoped viewport state ( `[INV-INSTANCE-01]`).
///
/// Everything that belongs to this terminal process, independent of which thread tab is
/// active. Lives as a sibling field on `App` alongside thread state so render and input
/// paths can split-borrow `&mut app.viewport` and the active thread simultaneously.
pub struct Viewport {
    /// Mounted UI instances and committed semantic geometry.
    pub ui: crate::shell::ui::ComponentTree,
    /// Drag gesture state.
    pub drag: SelectionDrag,
    /// Message index of the step currently resting under the mouse pointer.
    pub hovered_step: Option<usize>,
    /// Last measured transcript viewport height in rows.
    pub view_height: u16,
    /// Body height of the currently-open overlay modal.
    pub modal_body_height: u16,
    /// Epoch the breathing indicator is timed against.
    pub spinner_epoch: std::time::Instant,
    /// Epoch the empty-state help carousel is timed against.
    pub carousel_epoch: std::time::Instant,
    /// Which layout strategy arranges the transcript message stream.
    pub transcript_layout: crate::shell::render::layout::Strategy,
    /// Whether a disclosure toggle auto-scrolls to keep the toggled card well-placed.
    pub expand_auto_scroll: bool,
    /// Effective default-expand state for a reasoning trace.
    pub reasoning_default_expanded: bool,
    /// Per-surface receipt logs.
    pub logs: nuo_view::model::log::SurfaceLogs,
    /// The dashboard console's receipt transcript.
    pub host_console_log: Vec<crate::shell::overlays::ConsoleLine>,
}

/// `composer` state.
pub struct ComposerState {
    pub input: String,
    /// Caret position as a **byte** offset into `input` — the unit every local
    /// consumer uses (editor motions, the composer grid, the `@`-mention
    /// scanner). The completion wire contract is a **Unicode scalar** index;
    /// `Self::wire_cursor` is the one conversion between them.
    pub cursor_position: usize,
    pub input_scroll: usize,
    /// Whether the next composer render should move the input viewport to
    /// keep the logical caret visible. Editing and caret movement re-arm
    /// following; wheel browsing and drag-selection edge autoscroll suspend
    /// it so a render cannot immediately undo the user's scroll gesture.
    pub input_scroll_follow_cursor: bool,
    /// Edge-autoscroll direction armed while a mouse selection drag that
    /// started inside the composer leaves the input's text rows: `Some(true)`
    /// scrolls up (pointer above), `Some(false)` down. Stepped by the event
    /// loop's heartbeat tick so holding the pointer still at the edge keeps
    /// scrolling, and cleared when the pointer re-enters or the drag ends.
    pub input_drag_scroll: Option<bool>,
    /// Latched whenever the user finishes a completion: an `Enter` commit (any
    /// kind), an `Esc` dismiss, **or a slash-command accept via Tab/Enter**
    /// (a terminal accept — see `Self::accept_completion`). While `true`,
    /// the completion popup is suppressed even if `completion_kind()` would
    /// otherwise show one — so accepting a command does not immediately flash
    /// a subcommand menu or a collapsed single-exact-match list. Cleared by
    /// the next `InsertChar` / `Backspace` (the user is editing again, so
    /// live completions are once again useful). `@path` accepts via Tab do
    /// **not** latch — Tab is meant to keep cycling path candidates.
    pub completion_dismissed: bool,
    pub suggestion_index: Option<usize>,
    /// Backend-owned slash-command vocabulary published by the server.
    pub command_catalog: nuo_protocol::CommandCatalog,
    /// Latest race-checked completion rows returned by the server.
    pub backend_completions: Vec<nuo_protocol::InputCompletion>,
    /// Backend completion round-trip awaiting consumption by the loop.
    pub(crate) backend_completion_signal: Option<crate::shell::event_loop::CompletionSignal>,
    pub completion_response_input: Option<String>,
    pub completion_response_cursor: usize,
    pub completion_requested: Option<(String, usize)>,
    pub completion_request_id: u64,
    /// Images pasted (Ctrl+V) and waiting to be sent with the next message.
    /// Each entry is paired 1-to-1 with an `[Image #N]` chip inside
    /// `App::input`; the chip's `#N` is `index + 1` after
    /// `App::reconcile_attachments` has run.
    pub pending_images: Vec<ImagePart>,
    /// Large pasted text blocks staged behind `[Pasted text #N +M lines]`
    /// chips inside `App::input`. Each entry is the full original paste;
    /// the matching chip in the input is just a short label so the input
    /// box stays compact. Order matches the chip numbering.
    pub pending_text_pastes: Vec<String>,
    /// Atomic draft snapshot held while a transient sub-mode borrows the
    /// composer line ( `[INV-COMP-03]`).
    ///
    /// Same value type as a parked draft ([`nuo_view::composer_draft::ComposerDraft`]),
    /// because "the composer's text plus its caret plus its staged attachments"
    /// is one concept with two lifetimes: a *stash* that lives as long as a
    /// sub-mode, and a *park* that lives as long as the thread.
    pub stashed_draft: nuo_view::composer_draft::ComposerDraft,
    /// In-memory attachment cache for recorded history entries, keyed by
    /// `(text, session_id)` — see [`HistoryAttachments`]. Seeded by
    /// `Self::record_input_history`, consumed by the ↑/↓ and Ctrl+R recall
    /// paths so re-sending an interrupted or completed message restores its
    /// images and large pastes instead of shipping a bare chip label.
    pub history_attachments: HashMap<(String, Option<String>), HistoryAttachments>,
    /// FIFO insertion order of `Self::history_attachments` keys, so the
    /// cache can be pruned oldest-first when it outgrows its cap.
    pub history_attachments_order: VecDeque<(String, Option<String>)>,
    pub input_history: Vec<nuo_protocol::HistoryEntry>,
    /// **Derived** prompt rows for the viewed session, reconstructed from the
    /// transcript (see `Self::backfill_session_history`). Never persisted:
    /// the session file is the durable source of truth for thread
    /// content, so these rows exist only so the inline ↑/↓ recall
    /// can walk a resumed thread's prompts without this client having
    /// recorded them. Indexed by `input_history.len() + i` in
    /// `Self::current_session_history` — see `Self::history_entry`.
    /// Ordered oldest-first (transcript append order) so growth never shifts
    /// existing indices.
    pub session_history_backfill: Vec<nuo_protocol::HistoryEntry>,
    /// How many transcript messages `Self::backfill_session_history` has
    /// already consumed for the current session, so a long streaming session
    /// rescans only its tail. Reset to `0` on every viewed-session change.
    pub session_history_backfill_cursor: usize,
    /// Whether identical prompt text collapses to one history entry across
    /// sessions (`[input_history] dedup`, default `true`). Read by
    /// `Self::record_input_history` and threaded into the persisted merge.
    pub input_history_dedup: bool,
    /// Whether `/slash` command invocations are recorded into the input
    /// history (`[input_history] record_commands`, default `false`).
    pub input_history_record_commands: bool,
    /// Whether `record_input_history` actually touches
    /// SQLite storage. Production keeps this `true` (set from
    /// `main`'s TUI entry point); tests construct `App` directly and default
    /// it to `false`, so a unit test can never write (or truncate!) the
    /// user's real database — a bug that once
    /// polluted it with synthetic `prompt N` rows stamped `session-a`.
    /// In-memory history still behaves identically; only the database write is
    /// suppressed.
    pub input_history_persist: bool,
    /// The inline ↑/↓ history **pointer**. Together with the stashed draft
    /// this forms the input-history pointer model:
    ///
    /// - `None` — the composer shows the **draft** (the live, editable, remembered
    ///   input slot). This is the "newest" position: the input that has **not
    ///   been successfully sent** (still being composed, restored by a Phase-1
    ///   unsend, inserted from Ctrl+R, or recalled from the queue).
    /// - `Some(p)` — the composer shows history row `p` of the current session's
    ///   newest-first slice (`Self::current_session_history`), as a **read-only
    ///   snapshot**: edits made on a history row are temporary and are discarded
    ///   when the pointer moves away — coming back to the row reloads the
    ///   original text.
    ///
    /// ↑ moves the pointer toward older rows (and stashes the draft into
    /// its stash slot on the first press); ↓ moves it back toward the
    /// newest row and, past it, back to `None` (restoring the draft). A
    /// successful send clears the draft, because the input has been historicised
    /// and is no longer "unsent".
    /// The in-place history traversal cursor ( [INV-COMP-02]).
    pub history_index: Option<usize>,
    /// Target queue mode for the live composer while a round is running.
    pub composer_send_mode: ComposerSendMode,
    /// Pending steer items the user *deleted* (QueueDelete `D` in the modal)
    /// rather than recalled. `SteerCancelled` restores the text to the
    /// composer for a recall, but a deletion must not resurrect the text; the
    /// cancelled arm consults this set and skips the restore.
    pub suppress_steer_restore: std::collections::HashSet<(String, String)>,
    /// Session-affine outbox — the **next-round queue projection**. Pending
    /// items are never appended to the transcript; the activity strip shows the
    /// count/preview and the queue modal manages them.
    ///
    /// Ownership is split by state (see `QueuedDispatchState`): `Waiting` rows
    /// are a projection of the driver's `FollowUpQueue` — the server decides
    /// when they ship, and `QueueUpdated` rewrites them — while `Dispatching`
    /// and `Steering` rows exist only here (an in-flight ack, and a steer held
    /// in the running round). The client never dispatches this queue itself.
    pub pending_dispatch: VecDeque<QueuedDispatch>,
    /// Epoch milliseconds of the last composer submission. The ledger records
    /// when the provider was dispatched; together they let the latency timeline
    /// show what happened *before* dispatch (queue, context projection, hooks).
    pub last_submit_ms: Option<u64>,
    /// The caret's vertical-motion memory: the display column ↑/↓ aim for.
    /// Owned by the composer buffer, so it survives keystrokes but is
    /// invalidated by any move the caret makes on its own — see
    /// [`CaretMotion`].
    pub(crate) caret_motion: CaretMotion,
    /// Requests the operator submitted before the thread reached `Ready`.
    /// Flushed in order on the `Ready` transition; the server also buffers
    /// defensively, but the client-side queue keeps the UI honest.
    pub pending_prompts: Vec<nuo_protocol::AgentRequest>,
    /// When the live composer was last mirrored into the parked-draft ledger
    ///. Drives the autosave cadence so a crash loses at most one
    /// second of typing, without fsyncing on every keystroke.
    pub draft_autosave_at: std::time::Instant,
    /// **Which thread's draft the live buffers currently are**.
    ///
    /// The composer is one buffer and every thread has one draft, so exactly one
    /// identity must own the buffer at any instant — and a transition is
    /// precisely the moment the two can disagree. Recording the owner makes the
    /// handoff explicit and checkable: arriving at the thread already named here
    /// is a no-op (re-focusing the active tab must not reset a draft), and
    /// arriving anywhere else parks this buffer and installs that thread's.
    ///
    /// `None` before the first thread is known (a pre-attach client).
    pub draft_thread: Option<String>,
}

/// `human` state.
pub struct HumanState {
    /// Human-in-the-loop request queues (M1), each request bound to the
    /// thread that raised it ( `[INV-ASK-01]`). The applier owns the
    /// queues; `pending_permission` / `question` / `pending_input` remain the
    /// *mounted front* projections — the viewed thread's front request — that
    /// the sheets render.
    pub pending_permissions: super::asks::ThreadAsks<PermissionRequest>,
    pub pending_questions: super::asks::ThreadAsks<UserQuestionRequest>,
    pub pending_inputs: super::asks::ThreadAsks<nuo_protocol::StdinRequest>,
    /// The in-progress answers of questions whose thread was left before they
    /// were answered, by request id. Leaving a tab must not throw away the
    /// options a user already picked or the "Other" text already typed.
    pub parked_questions: HashMap<String, crate::shell::question_model::QuestionModel>,
    /// Full-duplex: which subagent (by parent tool-call id)
    /// surfaced a given permission / ask_user request, so the modal's reply
    /// can be tagged for down-routing.
    pub subagent_permission_parent: HashMap<String, String>,
    pub subagent_question_parent: HashMap<String, String>,
    pub pending_permission: Option<PermissionRequest>,
    /// The interaction sheet currently mounted in the composer slot, if any
    /// The slot's two sibling components — the draft editor
    /// and an AI-initiated sheet — are mutually exclusive: `Some(kind)` means
    /// the sheet has replaced the composer. App-level slot state, *not*
    /// router foreground identity.
    pub active_sheet: Option<crate::shell::sheet::SheetKind>,
    /// How many permission requests are queued in the runtime (front
    /// mirrored into `pending_permission`). `> 1` renders the `N queued`
    /// sheet badge.
    pub pending_permission_depth: usize,
    /// How many user questions are queued in the runtime behind the one
    /// mirrored into `App::question`. `> 0` renders the `+N` sheet badge.
    pub pending_question_depth: usize,
    /// The pending interactive-input request (L3.5 β) from an interactive
    /// `bash` command, or `None`. Set when a `RoundEvent::StdinRequest` arrives;
    /// the input-injection modal reads it for its prompt/command/secret.
    pub pending_input: Option<nuo_protocol::StdinRequest>,
    /// Dedicated input buffer for `SheetKind::InputInjection` (
    /// `[INV-INPUT-01]`). Structurally isolated from `ComposerState::input` so
    /// interactive stdin (including passwords) can never touch the thread's
    /// draft or reach the draft ledger on disk.
    pub stdin_input: String,
    /// Caret byte offset into [`Self::stdin_input`].
    pub stdin_cursor: usize,
    /// The open question (ask_user) modal's self-contained MVU state, or
    /// `None` when no question modal is open. Replaces the four separate
    /// `question_*` fields that previously scattered the modal's state across
    /// `App`; all interaction now flows through `QuestionModel::update`.
    pub question: Option<crate::shell::question_model::QuestionModel>,
    /// Scroll offset inside `Modal::Question`. Reset to 0 each time a question
    /// modal opens; clamped each frame by the modal's body renderer and, when
    /// `question_modal_follow` is set, nudged so the highlighted option stays on
    /// screen.
    pub question_scroll: usize,
    /// When true, the question modal's body scroll follows the ↑/↓ option
    /// highlight (the default after open / navigation). Cleared the moment the
    /// user scrolls manually (wheel / page keys) so they can browse a long
    /// option list freely, and re-set the moment they navigate again. Mirrors
    /// `session_modal_follow` / `history_modal_follow`.
    pub question_modal_follow: bool,
    pub permission_confirm_always: bool,
    /// Whether the inline permission sheet is expanded to show the full
    /// description + arguments. Collapsed by default so the prompt stays
    /// brief; "Details" toggles this.
    pub permission_show_details: bool,
    pub permission_scroll: usize,
    pub permission_max_scroll: usize,
}

/// One saved location on the Help tab's Vim-style jump stack (`Ctrl-o` / `Ctrl-i`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HelpJumpPoint {
    /// Top visible document line when leaving this point.
    pub scroll: usize,
    /// Focused hyperlink index in the document, if any.
    pub focused_link: Option<usize>,
    /// Section tag active at this point (displayed in the SceneBar trail).
    pub tag: String,
}

/// The Help manual tab's per-tab Vim-style hyperlinked reading state.
///
/// `snapshot` is the frame captured when the tab was opened; once the Help
/// scene is active the live `PaletteContext` describes Help, so a snapshot is
/// the only honest source for live keybinding projection.
#[derive(Debug, Clone, Default)]
pub(crate) struct HelpReferenceState {
    pub snapshot: Option<crate::shell::palette::PaletteContext>,
    /// Top visible document line.
    pub scroll: usize,
    /// Focused hyperlink index into `links` (`Enter` / `Ctrl-]` jumps here).
    pub focused_link: Option<usize>,
    /// Hovered hyperlink index under the mouse pointer, if any.
    pub hover_link: Option<usize>,
    /// Vim jump-back history stack (`Ctrl-o` / `Ctrl-t` / `Backspace` / `Alt-[`).
    pub jump_back: Vec<HelpJumpPoint>,
    /// Vim jump-forward history stack (`Ctrl-i` / `]` / `Alt-]`).
    pub jump_forward: Vec<HelpJumpPoint>,
    /// Active `/` search query.
    pub query: String,
    /// Whether the `/` search bar is currently capturing typed characters.
    pub searching: bool,
    /// Document line indices matching `query` (written by the renderer/index pass).
    pub search_matches: Vec<usize>,
    /// Current match index inside `search_matches` for `n` / `N` navigation.
    pub search_match_idx: usize,
    /// Tag name of the section currently at the top of the viewport.
    pub current_tag: String,
    /// Whether the next paint should scroll `focused_link` into view. A manual
    /// scroll clears it so wheel/line reading never fights the focus cursor.
    pub follow_focus: bool,
    /// Painted body height, written by the renderer so PgUp/PgDn move by one page.
    pub body_height: u16,
    /// Total rendered line count, written by the renderer.
    pub total_lines: usize,
    /// Total clickable/jumpable hyperlink count in the rendered document.
    pub link_count: usize,
    /// Flat hyperlink table `(line_idx, target_tag)` populated from the document.
    pub links: Vec<(usize, String)>,
    /// Tag definition map (`tag_name -> line_idx`) populated from the document.
    pub tags: std::collections::HashMap<String, usize>,
    /// Ordered section anchors `(line_idx, tag_name)` for live section tracking.
    pub section_anchors: Vec<(usize, String)>,
}

impl HelpReferenceState {
    /// Section tag that best names the current scroll position.
    pub fn section_tag_at_scroll(&self) -> String {
        if let Some((_, tag)) = self
            .section_anchors
            .iter()
            .rfind(|(line, _)| *line <= self.scroll)
        {
            return tag.clone();
        }
        if !self.current_tag.is_empty() {
            return self.current_tag.clone();
        }
        "nuo-help".to_string()
    }
}

impl HumanState {
    /// Whether `thread_id`'s agent is waiting on the user for any request
    /// ( `[INV-ASK-01]`).
    pub fn owes(&self, thread_id: &str) -> bool {
        self.pending_permissions.owes(thread_id)
            || self.pending_questions.owes(thread_id)
            || self.pending_inputs.owes(thread_id)
    }

    /// Overwrite and clear the dedicated stdin input buffer (`[INV-INPUT-01]`).
    pub fn clear_stdin_input(&mut self) {
        let mut bytes = std::mem::take(&mut self.stdin_input).into_bytes();
        bytes.fill(0);
        self.stdin_cursor = 0;
    }

    /// Take the dedicated stdin input buffer and reset its caret (`[INV-INPUT-01]`).
    pub fn take_stdin_input(&mut self) -> String {
        self.stdin_cursor = 0;
        std::mem::take(&mut self.stdin_input)
    }
}

/// `surfaces` state.
pub struct SurfacesState {
    /// Last observed `(active_thread_id, visible_thread_dialogs)` pair for
    /// declarative lease and stale-while-revalidate refresh reconciliation
    /// ( `[INV-SURFACE-14]`).
    pub(crate) last_visible_thread_dialogs:
        (Option<String>, Vec<crate::shell::surfaces::DialogKind>),
    /// Selection cursor for the **sheet/scene** surfaces (permission and
    /// question sheets, the input-injection prompt, and the Dashboard's host
    /// list). Floating dialogs no longer share it: each dialog entity owns its
    /// own cursor (`SurfaceRouter::dialogs`), so this is no longer a
    /// cross-dialog scratchpad field (`[INV-SURFACE-01]`).
    pub modal_index: usize,
    /// Body scroll offset of the config category list.
    pub config_scroll: usize,
    /// Which pane of the `/config` Settings View currently owns the keyboard.
    pub config_focus: crate::shell::overlays::ConfigFocus,
    /// Selected category in the `/config` Settings View (0..5).
    pub config_category: usize,
    /// Selected item/field index in the active category's detail pane.
    pub config_detail_index: usize,
    /// Detail row currently under the mouse pointer in the Settings detail
    /// pane, if any. Drives the row's hover band so the pointer and the keyboard
    /// cursor share one affordance; recomputed on pointer motion and cleared
    /// whenever the pointer leaves the pane or the category changes.
    pub config_hover_index: Option<usize>,
    /// Scroll offset for the `/config` detail pane body.
    pub config_detail_scroll: usize,
    /// Selected option index on the Blank Tab (`0..4`).
    pub blank_selected: usize,
    /// Hovered option index on the Blank Tab (`0..4`), if the pointer rests on one.
    pub blank_hover: Option<usize>,
    /// Active client packages, independent of server plugin configuration.
    pub cli_plugins: Vec<String>,
    pub extensions: nuo_host::extensions::Registry,
    /// Cached user theme files loaded on startup and refreshed
    /// when opening `/settings`. Keeps Settings rendering and Up/Down
    /// navigation 100% free of filesystem I/O (`[INV-ARCH-VIEW-ZERO-IO]`).
    pub theme_files: Vec<nuo_ui_primitives::ThemeFile>,
    /// What the pointer currently rests on inside the Tier 1 TabBar.
    ///
    /// Kept on the app rather than derived from the pointer position at draw
    /// time because the *committed* scene is the authority for what is under the
    /// pointer: the pill that painted the close mark is the pill that answers
    /// the click on it.
    pub tab_hover: Option<nuo_view::view_header::TabBarHover>,
    /// When the pointer arrived on [`Self::tab_hover`]'s **anchor** (a pill, the
    /// add affordance, or the rail).
    ///
    /// Deliberately not reset when the pointer steps from a pill onto its own
    /// close mark: that is one continuous visit, and restarting the clock there
    /// would rewind the title reveal under the user's pointer.
    pub tab_hover_since: Option<std::time::Instant>,
    /// Whether the last drawn frame had a TabBar hover title reveal in flight.
    ///
    /// Written by the draw, read by the event loop's `animating` predicate — the
    /// same one-way reporting the Models dialog uses for focused-row reveal
    /// So an idle strip costs no repaints while a hovered overflow
    /// still finishes its single pass.
    pub tab_reveal_active: bool,
    /// Whether the last drawn frame painted a live `Running` text shimmer on
    /// any *visible* TabBar pill. Driven strictly by the renderer so off-screen
    /// or hover-paused running tabs never burn 30Hz wakeups.
    pub tab_shimmer_active: bool,
    /// A `nuo settings <name>` startup request held until the page list
    /// exists: page order depends on which plugins the server reports, so the
    /// name cannot be resolved against an empty list.
    pub pending_settings_category: Option<String>,
    /// Latest authoritative configuration of every plugin the server reports
    /// (`QueryPluginConfig` when the Settings view opens, and every
    /// `PluginConfigUpdated` ack). The Settings left nav's plugin pages are
    /// derived from this snapshot, never hardcoded.
    pub plugin_configs: Vec<nuo_protocol::PluginConfigView>,
    /// Floating dropdown state and anchor for settings popup selectors (e.g.
    /// Web Search provider and Web Fetch reader selectors).
    pub config_dropdown: Option<(
        nuo_ui_primitives::components::dropdown::DropdownState<String>,
        nuo_ui_primitives::components::dropdown::DropdownAnchor,
    )>,
    /// Authoritative screen rectangle of the active settings detail row,
    /// updated during settings render to anchor popovers precisely.
    pub config_selected_rect: Option<graticule::Rect>,
    /// Live search filter substring for the dashboard thread fleet table.
    pub dashboard_filter: String,
    /// Whether the `/` inline filter search input is open on the dashboard.
    pub dashboard_filtering: bool,
    /// Whether the dashboard is currently displaying the Model Usage & Analytics view
    /// (`true`) or the Threads Fleet Orchestration view (`false`, default).
    pub dashboard_view_usage: bool,
    /// Scroll slot + selection-follow for the `/host` panel body.
    pub host_scroll: usize,
    pub host_modal_follow: bool,
    /// Which pane of the `/host` session dashboard owns the keyboard: the
    /// console/input region (default) or the sessions dock (`Tab` toggles).
    pub host_focus: crate::shell::overlays::DashboardFocus,
    /// Scroll offset for the dashboard's console pane.
    pub host_detail_scroll: usize,
    /// The dashboard's session preview modal: the session id
    /// opened by Enter on a dock selection. Selection alone never opens it;
    /// Esc closes. Read-only.
    pub host_preview: Option<String>,
    /// Scroll offset for the preview modal body.
    pub host_preview_scroll: usize,
    /// Whether the dashboard's inline new-session prompt is open. While true,
    /// the composer input buffer is the task description and Enter creates a
    /// session instead of attaching.
    pub host_prompting: bool,
    /// What the open dashboard prompt does on submit: `true` = create a new
    /// session (from `n`), `false` = prompt the selected session (from `p`).
    pub host_prompt_new: bool,
    /// Whether the dashboard's kill confirmation is armed: `k` on a dock
    /// selection asks first (`k` again confirms within the window, anything
    /// else cancels). Killing is irreversible, so it stays a two-surface
    /// gesture like the queue's `Shift+D`.
    pub host_kill_confirm: Option<String>,
    /// Id the armed kill confirmation refers to (kept separately so a dock
    /// selection move between presses can be compared against it).
    pub host_kill_confirm_id: Option<String>,
    /// Scroll offset of the log scene's body.
    pub command_log_scroll: usize,
    /// `/host` Enter on a hosted session: the id to switch to, read by the
    /// caller after the TUI exits to re-attach.
    pub switch_to_target: Option<String>,
    /// Entries recently run from the command palette (the command palette design).
    pub(crate) palette_recents: crate::shell::palette::Recents,
    /// Pending "copy the rows this fold hides" request, published by a click on
    /// a folded command body's `copy` verb.
    ///
    /// The pointer handler holds no clipboard channel (the write is an async task
    /// owned by the action loop), so the click states the *intent* and the loop
    /// serves it — the same resolution the keyboard path uses, which is what keeps
    /// one verb from having two different copy implementations.
    pub pending_fold_copy: Option<usize>,
    /// Optional opening prompt to submit after re-attaching to a forked child
    /// (`switch_to_target`). Set when a retired `/btw <prompt>` steer forks,
    /// so the aside's question lands in the new branch (`[INV-DEPR-01]`).
    pub switch_to_prompt: Option<String>,
    /// Which full-screen overlay (if any) the TUI opened straight into at
    /// startup instead of a thread view. In that mode the overlay is not
    /// a transient modal — there is no thread the user asked for behind
    /// it — so closing it must quit the program rather than drop into an empty
    /// chat. Cleared (set to [`crate::shell::StartupOverlay::None`]) once a
    /// session is opened from the picker. Always `None` for the in-session
    /// `/sessions` modal, which just dismisses on Esc/click-out.
    pub startup_overlay: crate::shell::StartupOverlay,
    /// Lowercase provider name → whether a usable API key is configured.
    pub key_status: HashMap<String, bool>,
    /// Live model-picker snapshot (default id + per-model favorite / key-ready
    /// / last-used). Drives the `/models` and `/connections` pickers' rendering
    /// and sort order. Refreshed from the response listener each frame.
    pub provider_picker: ProviderPickerSnapshot,
    /// Whether the server has delivered at least one authoritative
    /// `ProviderPickerSnapshot`. Distinguishes "startup snapshot not received
    /// yet" (suppress false setup warning) from "synced with zero connections"
    /// (surface `LandingGuidance::NeedsProvider`).
    pub provider_picker_synced: bool,
    /// Create-connection templates projected from the server's live provider
    /// specs. Replaced whenever a `ProviderPickerSnapshot` arrives.
    pub connection_templates: Vec<nuo_view::providers::ConnectionTemplate>,
    /// Theme.
    pub theme: Theme,
    /// Terminal capability profile.
    pub profile: graticule::TerminalProfile,
    /// User-supplied ASCII logo lines loaded at startup from
    /// `$XDG_CONFIG_HOME/nuo-cli/logo.txt` (clamped to the empty-state bounding
    /// box). `None` when no user logo is present → built-in wordmark is used.
    /// Passed into the empty-state hero via `TranscriptProps::logo`.
    pub logo: Option<Vec<String>>,
    /// User remaps of the full-screen-view surface verbs (`session.*` dotted
    /// keys). The Session/Subagent/Side resolvers and the composer
    /// hint row consult it.
    pub surface_overrides: crate::shell::keymap::SurfaceOverrides,
    /// Canonical active color-scheme id (`zen`, a built-in preset, or
    /// `custom`). The renderer theme is rebuilt from this value immediately
    /// when the Appearance page applies a choice.
    pub color_scheme: String,
    /// Last persisted custom semantic palette. Retained while a preset is
    /// active so switching schemes never discards the user's colors.
    pub custom_color_scheme: nuo_ui_primitives::ColorSchemeConfig,

    /// Whether clicking outside a dismissable modal closes it (mirroring Esc).
    /// From `[tui] click_outside_dismiss` (default `true`): when true, an
    /// outside click dismisses a dismissable modal like Esc (the draft is
    /// parked, so nothing is lost). Modals holding precious in-progress input
    /// are never click-dismissable regardless of this flag, and the `nuo
    /// resume` startup picker's click-outside still quits. Esc / Ctrl+C always
    /// close/quit regardless of this flag.
    pub click_outside_dismiss: bool,
    /// The Help reference tab state.
    pub(crate) help_reference: HelpReferenceState,
    /// User remaps of the global chords (`[keybindings]` config).
    /// Resolution and the visible keycaps both consult it, so a remapped
    /// binding fires and advertises consistently.
    pub key_overrides: crate::shell::keymap::GlobalOverrides,
    /// Show a brief "copied" toast. Held until this deadline elapses so the
    /// duration is wall-clock consistent regardless of the event-loop cadence.
    pub copy_toast_until: Option<std::time::Instant>,
    pub copy_toast_message: String,
    pub copy_toast_failed: bool,
    /// A transient notice toast (command acknowledgments such as
    /// `/delegate on`, routed to the toast layer by `nuo_view::model::layer`). Unlike the
    /// inline `MessageKind::Notice`, this never enters the transcript: it
    /// renders as a top-right bubble that fades on its own, mirroring the copy
    /// toast. Severity drives the bubble's accent color. Held until
    /// `notice_toast_until` elapses so the duration is wall-clock consistent
    /// regardless of the loop cadence. A newer toast replaces an in-flight one.
    pub notice_toast_until: Option<std::time::Instant>,
    pub notice_toast_message: String,
    /// The subsystem tag painted on the fault bubble (`backend`, `copy`, …) so
    /// the bubble names the same topic the viewer will show.
    pub notice_toast_topic: String,
    pub notice_toast_severity: NoticeSeverity,
    /// When set (e.g. via `NUO_DEV_TOAST`), keeps the toast pinned during keypresses for visual dev inspection.
    pub dev_toast_pinned: bool,
    /// Deadline until which a second Ctrl+C quits. Wall-clock based (like
    /// the copy/notice toasts) so the quit window is a real duration —
    /// previously this was a per-tick counter, which stretched the intended
    /// ~2s window to ~20s whenever the loop idled at its 1s heartbeat.
    pub ctrl_c_armed_until: Option<std::time::Instant>,
    /// Deadline until which a second Esc interrupts the running task.
    /// Wall-clock based for the same reason as `ctrl_c_armed_until`: the
    /// loop wakes far more often than its 100ms animation heartbeat (every
    /// keystroke, mouse move, stream delta, and dirty-notify), so the old
    /// 20-tick counter burned the intended ~2s window in a few hundred
    /// milliseconds — the "Esc again interrupts" toast flashed and vanished
    /// before a second press could land.
    pub esc_armed_until: Option<std::time::Instant>,
    /// Pending provider-delete confirmation overlay. `Some(id)` means the
    /// confirm dialog is open over the Connections list: the provider
    /// `id` is staged for deletion and waits on the user's choice. Set when
    /// `Shift+D` lands on a deletable custom provider; cleared on Cancel, Esc,
    /// outside-click, and after a confirmed Delete dispatches the request.
    pub pending_provider_delete: Option<String>,
    /// Focused button in the provider-delete confirm overlay. Defaults to
    /// [`ProviderDeleteChoice::Cancel`] (the safe choice) each time the overlay
    /// opens; ←/→/Tab move between the two buttons.
    pub provider_delete_focus: ProviderDeleteChoice,
    pub(crate) thoughts: crate::shell::thoughts::Thoughts,
    /// The parked drafts, one per thread.
    ///
    /// Owned here rather than on each tab: a tab is a view, and the text belongs
    /// to the thread. This is the only place an unsent draft can outlive the
    /// view that held it — and the only place it outlives the process.
    pub drafts: crate::shell::draft_store::DraftLedger,
    /// Authoritative foreground surface: the root Scene plus the LIFO overlay
    /// stack floating over it. The router is the single navigation
    /// truth — there is no parallel `active_modal` / `active_panel` /
    /// `current_view` mirror to read instead.
    pub(crate) surfaces: crate::shell::surfaces::SurfaceRouter,
    /// MRU open order of dialogs. Dialog *state* lives in the
    /// encapsulated entities (`SurfaceRouter::dialogs`); this store only tracks
    /// which dialogs have been opened and in what order.
    pub(crate) surface_store: crate::shell::surfaces::SurfaceStore,
}

/// `provider_editor` state.
pub struct ProviderEditorState {
    /// Provider id targeted by the unified key editor (`Modal::ModelEditor`).
    pub editor_target: Option<String>,
    /// Which editor field is focused. `0` = API key (text entry); `1` = effort
    /// (←/→ cycling); `2` = thinking (Space toggle, when available). The
    /// effort/thinking rows are only shown for models that expose those controls,
    /// so `editor_field` is clamped to `0` otherwise.
    pub editor_field: u8,
    /// API-key buffer for the editor (the input line is borrowed for the
    /// focused field).
    pub editor_key: String,
    /// Wire model id the key editor will activate once a key is entered (carried
    /// from the Models-picker selection or the provider's current model; not
    /// user-editable).
    pub editor_model: String,
    /// When true, `Modal::ModelEditor` edits the selected provider model's
    /// channel settings only (for example OpenAI effort or Anthropic
    /// effort/thinking), not the provider API key or active provider.
    pub editor_model_settings_only: bool,
    /// Current reasoning-effort selection in the key editor, as a lowercase wire
    /// string. Defaults to `"high"`; cycled with ←/→ over the selected model's
    /// supported levels.
    pub editor_effort: String,
    /// The effort ladder the edited route actually supports, as wire strings in
    /// ascending depth. Captured from the picker snapshot when the editor opens
    /// (the server's resolution), **not** re-derived client-side: this
    /// binary does not link `nuo-providers`, so `resolve_model` sees no
    /// baseline table and would render an empty ladder (the node slider would
    /// collapse to a bare value row). Empty means the route exposes no effort
    /// knob, and the editor shows the value-only fallback.
    pub editor_effort_levels: Vec<String>,
    /// Whether the selected model exposes a separate thinking on/off switch.
    /// OpenAI GPT effort has no separate thinking field, so this is false
    /// there; Anthropic adaptive channels set it true.
    pub editor_thinking_available: bool,
    /// Current extended-thinking on/off selection in the key editor. Defaults
    /// to `true` (adaptive thinking on — the recommended mode for Claude).
    /// Toggled with Space when `Self::editor_thinking_available` is true;
    /// orthogonal to effort.
    pub editor_thinking: bool,
    /// Capability-override tri-state for **vision** (layer 1), shown
    /// in the per-model settings editor. Cycled with Space: `None` = inherit
    /// (no override) → `Some(true)` force on → `Some(false)` force off.
    pub editor_vision_override: Option<bool>,
    /// Capability-override tri-state for **tool calling**, same cycling and
    /// semantics as `Self::editor_vision_override`.
    pub editor_tool_override: Option<bool>,
    /// Focused field of the provider editor (`Modal::CustomProvider`) as an
    /// index into `Self::custom_fields` — the per-template visible field set
    /// (Name / Base URL / Token / Model / Protocol / Client Identity). Text
    /// fields borrow the composer line; selectors are cycled inline.
    pub custom_field: u8,
    /// The ordered visible fields of the provider editor, chosen by the active
    /// template (create) or the edited connection's provider (edit). Empty when
    /// no editor is open.
    pub custom_fields: Vec<CustomField>,
    /// Wire protocol of the connection being created/edited. Curated providers
    /// carry their fixed wire; the `custom` provider exposes this as an inline
    /// selector.
    pub custom_protocol_wire: String,
    /// Connection budget policy configured in create/edit modal.
    pub custom_budget: nuo_protocol::ConnectionBudget,
    /// Models seeded by the active template (create mode). Submitted as the
    /// provider's model list unless the editor exposes a free-text Model field
    /// (then the single typed model is submitted instead). Empty in edit mode.
    pub custom_models: Vec<String>,
    /// Base URL placeholder for the active template (the expected endpoint shape).
    pub custom_url_hint: String,
    /// Template-specific user agent carried into newly-created channels.
    pub custom_user_agent: Option<String>,
    /// How newly-created connections authenticate (from the selected template).
    pub custom_auth: nuo_protocol::ConnectionAuth,
    /// The **model provider id** the active create flow was seeded from, or
    /// `None` in edit mode / when no template is active. Sent as
    /// `AddConnection::provider` (the wire field): it is the
    /// connection's durable provider binding, and the catalog resolves the
    /// connection's models from it on later startups.
    pub custom_provider_id: Option<String>,
    /// True while an "Add curated connection → OAuth" flow is in flight.
    pub awaiting_oauth_add: bool,
    pub oauth_pending_message: String,
    pub oauth_pending_url: String,
    pub oauth_pending_user_code: String,
    pub oauth_pending_error: Option<String>,
    /// Selected copyable card in OAuth Pending modal (0 = URL, 1 = Code).
    pub oauth_selected_item: usize,
    /// Scroll offset for the OAuth pending modal body. Reset when the modal
    /// opens or its content changes.
    pub oauth_scroll: usize,
    /// Scroll offset for the custom-provider editor body. Rendered body sets
    /// the upper bound automatically.
    pub custom_scroll: usize,
    /// When `Some(id)`, the provider editor is **editing** the existing user
    /// provider `id` (meta only: Name/Base URL/Token; models stay managed in the
    /// Models picker). `None` is create mode.
    pub custom_edit_id: Option<String>,
    /// Provider-editor buffers holding the unfocused text fields (the focused one
    /// lives in the borrowed composer line). Name / Base URL / Token / Model.
    pub custom_name: String,
    pub custom_base_url: String,
    pub custom_token: String,
    pub custom_model: String,
    /// Selected row of the provider-template chooser (`Modal::ProviderPreset`),
    /// indexing `SurfacesState::connection_templates`. Cycled with `↑/↓`.
    pub preset_choice: usize,
    /// Scroll offset for the template-chooser body. The rendered body
    /// sets the upper bound automatically (via `render_body`), and `↑/↓` move
    /// the selection so the chosen template stays on-screen.
    pub preset_scroll: usize,
}

/// `telemetry` state.
pub struct TelemetryState {
    /// Shared token-source ledger (reported vs. estimated token accounting),
    /// read by the Telemetry modal.
    pub token_ledger: Option<Arc<nuo_protocol::TokenSourceLedger>>,
    /// Latest session-scoped AI context snapshot from the harness.
    pub context_tokens: Option<nuo_protocol::ContextTokenSnapshot>,
    /// Per-session context snapshots (M1): the applier keys them by
    /// session; the render loop projects the *viewed* session's value into
    /// `context_tokens` each frame.
    pub context_tokens_by_session: HashMap<String, nuo_protocol::ContextTokenSnapshot>,
    /// Cross-session usage-statistics report ( [INV-USAGE-01]).
    /// Session-independent: it aggregates the durable store under `data/usage/`,
    /// which survives session cleanup.
    pub usage_stats: Option<nuo_protocol::usage_stats::UsageStatsReport>,
    /// Whether an on-demand usage report fetch is currently in flight.
    pub usage_loading: bool,
    /// Scroll offset for the model usage statistics report view.
    pub usage_scroll: usize,
    /// Provider quota pool snapshot (`QueryProviderQuotas`).
    pub provider_quotas: Option<nuo_protocol::ProviderQuotaSnapshot>,
    /// Cached connection usage states for ambient indicators.
    pub connection_usages: std::collections::HashMap<String, nuo_protocol::ConnectionUsageState>,
    /// Client-side SWR cache of connection inspection details keyed by connection name.
    pub connection_details: std::collections::HashMap<String, nuo_protocol::ConnectionDetail>,
}

/// Client-side transport connection lifecycle ( `[INV-SRVPHASE-05]`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientLinkPhase {
    /// Discovering, spawning, dialing, or handshaking with the Nuo server.
    Connecting { label: String },
    /// Connected to a Nuo server (`server_id` identifies the server boot instance).
    Connected { server_id: String },
    /// Backing off before re-dialing after a dropped link or server restart.
    Reconnecting {
        endpoint: String,
        attempt: u32,
        max_attempts: u32,
        delay_ms: Option<u64>,
    },
    /// Exhausted retry budget or fatal connection error.
    Failed { message: String },
}

/// `link` state.
pub struct LinkState {
    pub tx: mpsc::Sender<crate::shell::client::ClientOutbound>,
    pub should_quit: Arc<AtomicBool>,
    /// Wall-clock instant of the last user key press or input edit. Used by
    /// the event loop to quiesce background animation redraws while active
    /// composition / typing is in progress.
    pub last_key_press: std::time::Instant,
    /// Dead-link latch (D6): set the first time an outbox send
    /// fails (the session driver's receiver is gone) or the reader dies.
    pub link_down: bool,
    /// The link died and reconnection is requested.
    pub relink_requested: bool,
    /// The operator asked for an in-place restart (`/restart`).
    ///
    /// A latch rather than an immediate `exec`: the event loop must unwind far
    /// enough to restore the terminal and flush the desk before the image is
    /// replaced (`[INV-HANDOFF-05]`).
    pub restart_requested: bool,
    /// A background `/update` install in flight.
    ///
    /// The receiver is polled once per frame so the outcome lands in the notice
    /// log; `None` means no update is running.
    pub update_task: Option<tokio::sync::oneshot::Receiver<Result<String, String>>>,
    /// Cached outcome of the rate-limited background release check, shared so
    /// the client can also notice when a connected `nuo-server` is behind.
    pub update_check: Option<crate::update::check::CheckRecord>,
    /// `server_id` for which a server-update notice has already been emitted,
    /// avoiding duplicate notices on reconnect to the same server boot.
    pub server_update_notified_id: Option<String>,
    /// Client transport connection phase projected above `ServerPhase` and
    /// `ThreadPhase` ( `[INV-SRVPHASE-05]`).
    pub phase: ClientLinkPhase,
    /// Instant when `phase` last transitioned (used for 120ms anti-flicker hysteresis).
    pub phase_since: std::time::Instant,
    /// Last observed `server_id` from `Wire::ServerHello` to detect server
    /// restarts across reconnects.
    pub known_server_id: Option<String>,
    /// Transport selected at launch, retained across reconnects.
    pub remote: bool,
    /// True when an in-process `ConnectionSupervisor` owns reconnection in-place
    /// so `App` never tears down across link drops.
    pub supervised: bool,
    /// Cancels an in-flight connect or reconnect backoff when the user aborts.
    pub supervisor_cancel: Option<tokio_util::sync::CancellationToken>,
    /// Wakes the supervisor immediately when an outbox send detects a dead channel.
    pub supervisor_reconnect_notify: Option<Arc<tokio::sync::Notify>>,
    /// One-shot backend navigation signals (M1): the applier latches
    /// them; the loop consumes and clears when it mounts the surface.
    pub open_sessions_signal: bool,
    pub open_tree_signal: bool,
    /// Client-side SWR cache of the server's endpoint status report (`/port`).
    pub server_endpoints: Option<nuo_protocol::ServerEndpointsReport>,
}

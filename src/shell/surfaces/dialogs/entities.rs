//! Dialog entity definitions: one struct per floating surface.

use super::input::input_dialog;
use super::render::render_dialog;
use super::*;

/// Define a dialog entity with the flattened navigation fields shared by every
/// dialog, plus entity-specific fields, and the `DialogView` boilerplate.
macro_rules! dialog_entity {
    (
        $name:ident, $kind:ident,
        { $( $(#[$meta:meta])* $field:ident : $ty:ty = $default:expr ),* $(,)? }
    ) => {
        #[derive(Debug, Clone)]
        pub struct $name {
            /// Selection cursor over the dialog's projected rows.
            pub index: usize,
            /// Body scroll offset.
            pub scroll: usize,
            /// Whether body scroll follows the selection.
            pub follow: bool,
            /// Whether the in-dialog key-reference sub-layer is open.
            pub keys_open: bool,
            /// Scroll offset of the key-reference sub-layer.
            pub keys_scroll: usize,
            $( $(#[$meta])* pub $field: $ty, )*
        }

        impl Default for $name {
            fn default() -> Self {
                Self {
                    index: 0,
                    scroll: 0,
                    follow: true,
                    keys_open: false,
                    keys_scroll: 0,
                    $($field: $default,)*
                }
            }
        }

        impl DialogView for $name {
            fn kind(&self) -> DialogKind {
                DialogKind::$kind
            }
            fn kind_static() -> DialogKind {
                DialogKind::$kind
            }
            fn handle_input(
                &mut self,
                action: &InputAction,
                app: &mut crate::shell::App,
                viewed_session_id: &str,
            ) -> DialogOutcome {
                input_dialog(self, action, app, viewed_session_id)
            }
            fn render(
                &mut self,
                frame: &mut Frame,
                area: Rect,
                ctx: &mut DialogRenderCtx<'_>,
            ) -> Option<Rect> {
                render_dialog(self, frame, area, ctx)
            }
            fn nav_index(&self) -> usize {
                self.index
            }
            fn set_nav_index(&mut self, value: usize) {
                self.index = value;
            }
            fn keys_open(&self) -> bool {
                self.keys_open
            }
            fn set_keys_open(&mut self, open: bool) {
                self.keys_open = open;
                if !open {
                    self.keys_scroll = 0;
                }
            }
            fn keys_scroll_mut(&mut self) -> &mut usize {
                &mut self.keys_scroll
            }
            fn reset(&mut self) {
                *self = Self::default();
            }
            fn as_any(&self) -> &dyn Any {
                self
            }
            fn as_any_mut(&mut self) -> &mut dyn Any {
                self
            }
            fn into_any(self: Box<Self>) -> Box<dyn Any> {
                self
            }
            fn clone_box(&self) -> Box<dyn DialogView> {
                Box::new(self.clone())
            }
        }
    };
}

dialog_entity!(ToolsDialog, Tools, {
    /// `true` while the tool-detail sub-view is open.
    info_detail: bool = false,
    /// Body scroll offset of the tool-detail sub-view.
    info_scroll: usize = 0,
});
dialog_entity!(McpDialog, Mcp, {});

dialog_entity!(SkillsDialog, Skills, {
    /// Row whose detail block is expanded, if any.
    expanded: Option<usize> = None,
});

dialog_entity!(PermissionsDialog, Permissions, {});

// The workspace trust manager: a browse surface over the project's asset domains.
// Session-scoped like its neighbours, because the cursor belongs to the thread the operator
// was looking at.
dialog_entity!(WorkspaceTrustDialog, WorkspaceTrust, {});
dialog_entity!(UsageStatsDialog, UsageStats, {});
dialog_entity!(QuotasDialog, Quotas, {
    /// Row whose detail block is expanded, if any.
    expanded: Option<usize> = None,
});

dialog_entity!(ThreadStatsDialog, ThreadStats, {});

/// Stable identity of one provider attempt inside a round.
///
/// Includes both `actor_id` and `turn` so multi-turn rounds and subagent calls
/// (`subagent:<call_id>`) never collide when opening the Attempt Inspector.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraceAttemptKey {
    pub round: u64,
    pub actor_id: String,
    pub turn: u32,
    pub attempt: u32,
}

/// Active view inside [`SessionTraceDialog`] ( `[INV-TRACE-02]`).
///
/// Navigation is orthogonal:
/// - `Enter` enters child containers (`Rounds` -> `Turns`), inert on leaves and inspectors;
/// - `i` inspects the highlighted item (`Rounds` -> `RoundInfo`, `Turns` -> `AttemptInfo`);
/// - `Esc` steps back one layer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum TraceView {
    /// L1: list of rounds in this session.
    #[default]
    Rounds,
    /// L1 info sub-view (`i`): deterministic timing breakdown, activity, and token totals.
    RoundInfo,
    /// L2: list of turns/attempts inside the entered round (`Enter` from L1).
    Turns,
    /// L2 info sub-view (`i`): latency waterfall and context space for one attempt.
    AttemptInfo(TraceAttemptKey),
}

impl TraceView {
    /// Whether the dialog is currently showing a read-only inspector sub-view.
    pub fn is_inspector(&self) -> bool {
        matches!(self, Self::RoundInfo | Self::AttemptInfo(_))
    }
}

dialog_entity!(SessionTraceDialog, SessionTrace, {
    /// Active view/depth inside the session trace dialog.
    view: TraceView = TraceView::Rounds,
    /// Selected turn/attempt index in the L2 turns table.
    turn_cursor: usize = 0,
    /// Scroll offset for read-only inspector sub-views (`RoundInfo` / `AttemptInfo`).
    info_scroll: usize = 0,
});

dialog_entity!(ContextPlanDialog, ContextPlan, {
    /// `true` while the selected block's rendered body is expanded.
    ///
    /// The body is a sub-view, not a second panel: the row list stays the
    /// document, and expanding one row is how a reader asks "what does this
    /// block actually say" without leaving the plan.
    body_open: bool = false,
    /// The visual row of each block in the most recent paint.
    ///
    /// Written by the renderer, read by click hit-testing. Without
    /// it a click would have to rebuild the body and guess an order the paint may
    /// not have used (the expanded body shifts every row below it).
    block_rows: Vec<usize> = Vec::new(),
});

dialog_entity!(QueueDialog, Queue, {});

dialog_entity!(ModelsDialog, Models, {
    /// Whether the search sub-layer owns the embedded input.
    search: bool = false,
    /// Embedded filter query (self-contained; never the composer line).
    query: TextInput = TextInput::default(),
    /// Whether a catalog refresh is in flight.
    refreshing: bool = false,
    /// `true` while the model-info sub-view is open.
    info_detail: bool = false,
    /// Body scroll offset of the model-info sub-view.
    info_scroll: usize = 0,
    /// Whether the focused row is currently revealing a cell that does not fit
    /// (`[INV-TUI-MARQUEE-01]`). Written by the draw, read by the event loop:
    /// the animation heartbeat stays alive exactly while something moves and
    /// sleeps the moment nothing does, so an idle list costs no repaints.
    reveal_active: bool = false,
});

dialog_entity!(ConnectionsDialog, Connections, {
    /// Whether the search sub-layer owns the embedded input.
    search: bool = false,
    /// Embedded filter query (self-contained; never the composer line).
    query: TextInput = TextInput::default(),
    /// Whether a catalog refresh is in flight.
    refreshing: bool = false,
    /// `true` while the connection-info sub-view is open.
    info_detail: bool = false,
    /// Body scroll offset of the connection-info sub-view.
    info_scroll: usize = 0,
    /// The connection id the sub-view is about.
    detail_target: String = String::new(),
    /// The server's answer for `detail_target`; `None` while it is in flight.
    detail: Option<nuo_protocol::ConnectionDetail> = None,
});

impl ConnectionsDialog {
    /// Drill into `id`: the sub-view shows only the answer for that id.
    pub fn open_detail(&mut self, id: &str) {
        self.info_detail = true;
        self.info_scroll = 0;
        self.detail_target = id.to_string();
        self.detail = None;
    }

    /// Back out of the drill-in to the list.
    pub fn close_detail(&mut self) {
        self.info_detail = false;
        self.info_scroll = 0;
        self.detail_target.clear();
        self.detail = None;
    }
}

// The active thread's connection, opened from the ModelBar. A
// separate entity from the management list so inspecting this thread's
// connection never locks the frame: it lives in the scene layer and ends with
// the chat scene. It owns its own projection, so a drill-in from the
// Connections list cannot overwrite what it shows.
dialog_entity!(ConnectionDetailDialog, ConnectionDetail, {
    /// The connection id being inspected.
    target: String = String::new(),
    /// The server's answer for `target`, once it lands.
    detail: Option<nuo_protocol::ConnectionDetail> = None,
});

/// Scroll state of the read-only history preview that takes the composer
/// slot while Ctrl+R is open.
///
/// The preview owns its own viewport: the list above it is walked by the
/// selection cursor (with the wheel as a manual scroll), while the preview is
/// paged by `PgUp`/`PgDn` and by the wheel over its own rows. Keeping the two
/// offsets separate is what lets a long entry be read without moving the
/// selection away from it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HistoryPreviewState {
    /// First wrapped row of the selected entry shown at the top of the pane.
    pub offset: usize,
    /// Re-anchor the next paint to the first fuzzy match (or the top when the
    /// query is empty). Set whenever the selected entry or the query changes
    /// and cleared by the paint that applies it, so re-selecting or refining
    /// never drops the reader at a stale offset.
    pub anchor_pending: bool,
    /// Rows below the last paint's window (`total - visible`). Written by the
    /// preview renderer; the paging keys clamp against the same number the
    /// paint used.
    pub max_scroll: usize,
    /// Text rows the last paint could show — the paging step. `1` until the
    /// first paint reports the real geometry.
    pub page: usize,
}

impl Default for HistoryPreviewState {
    fn default() -> Self {
        Self {
            offset: 0,
            anchor_pending: true,
            max_scroll: 0,
            page: 1,
        }
    }
}

impl HistoryPreviewState {
    /// Start a new preview from its anchored position (the top, or the first
    /// fuzzy match once the renderer knows the wrapped layout).
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Re-anchor the next paint after the selected entry or the query
    /// changed. Any in-flight scroll belongs to the previous entry and is
    /// dropped by that paint.
    pub fn reanchor(&mut self) {
        self.anchor_pending = true;
    }

    /// Move the window by `delta` rows (negative = toward the top), clamped
    /// to the range the last paint reported. Manual scrolling cancels a
    /// pending anchor so the next paint keeps the reader's position.
    pub fn scroll_lines(&mut self, delta: isize) {
        self.anchor_pending = false;
        self.offset = if delta < 0 {
            self.offset.saturating_sub(delta.unsigned_abs())
        } else {
            self.offset.saturating_add(delta as usize)
        }
        .min(self.max_scroll);
    }

    /// Page the preview one viewport up.
    pub fn page_up(&mut self) {
        self.scroll_lines(-(self.page.max(1) as isize));
    }

    /// Page the preview one viewport down.
    pub fn page_down(&mut self) {
        self.scroll_lines(self.page.max(1) as isize);
    }

    /// Jump to the first row.
    pub fn to_top(&mut self) {
        self.anchor_pending = false;
        self.offset = 0;
    }

    /// Jump to the last window.
    pub fn to_bottom(&mut self) {
        self.anchor_pending = false;
        self.offset = self.max_scroll;
    }
}

dialog_entity!(HistorySearchDialog, HistorySearch, {
    /// Dedicated fuzzy search query owned by the dialog (`[INV-INPUT-01]`,
    /// ). Never borrows or touches `ComposerState::input`.
    query: TextInput = TextInput::default(),
    /// Scroll state of the read-only preview painted in the composer slot.
    preview: HistoryPreviewState = HistoryPreviewState::default(),
    /// Screen row of the list body's first painted row and the body's painted
    /// height. Written by the panel renderer, read by pointer hit-testing and
    /// hover so a click addresses exactly the row that was drawn, whatever
    /// padding the active elevation gives the panel.
    body_top: u16 = 0,
    body_height: u16 = 0,
});

impl HistorySearchDialog {
    /// Reset the transient preview and paint bookkeeping when the panel is
    /// dismissed, re-opened, or its result set is rebuilt.
    pub fn reset_preview(&mut self) {
        self.preview.reset();
        self.body_top = 0;
        self.body_height = 0;
    }
}

dialog_entity!(ThreadsDialog, Threads, {
    /// `true` while the session-info sub-view is open.
    info_detail: bool = false,
    /// The thread id the info sub-view is inspecting.
    detail_target: String = String::new(),
    /// Body scroll offset of the session-info sub-view.
    info_scroll: usize = 0,
    /// Whether the sessions list round-trip is in flight.
    loading: bool = true,
    /// Expanded trunk session ids in the hierarchical picker.
    expanded: HashSet<String> = HashSet::new(),
});

impl ThreadsDialog {
    /// Open the thread-info drill-in for `id`.
    pub fn open_detail(&mut self, id: &str) {
        self.info_detail = true;
        self.detail_target = id.to_string();
        self.info_scroll = 0;
    }

    /// Back out of the thread-info drill-in to the list.
    pub fn close_detail(&mut self) {
        self.info_detail = false;
        self.detail_target.clear();
        self.info_scroll = 0;
    }
}

/// Backward-compatible alias for [`ThreadsDialog`].
pub type SessionsDialog = ThreadsDialog;

dialog_entity!(SessionTreeDialog, SessionTree, {});

dialog_entity!(PaletteDialog, Palette, {
    /// Live fuzzy query.
    query: TextInput = TextInput::default(),
    /// Selected row in the palette.
    selected: usize = 0,
});

impl PaletteDialog {
    /// The switcher is ephemeral: opening it always starts from a clean slate.
    pub fn begin(&mut self) {
        self.query.clear();
        self.selected = 0;
        self.scroll = 0;
    }
}

dialog_entity!(PortShareDialog, PortShare, {
    port: u16 = 0,
    active: bool = false,
    local_path: String = String::new(),
    notice: Option<String> = None,
    loading: bool = false,
    loaded: bool = false,
});

impl PortShareDialog {
    pub fn begin(&mut self) {
        self.notice = None;
    }
}

dialog_entity!(HelpDialog, Help, {});

/// Scope filter active inside [`NoticesDialog`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NoticesFilter {
    #[default]
    All,
    Faults,
    CurrentThread,
}

impl NoticesFilter {
    /// Advance to the next filter in the cycle. Skips `CurrentThread` when no
    /// thread is active.
    pub fn next(self, has_thread: bool) -> Self {
        match self {
            Self::All => Self::Faults,
            Self::Faults if has_thread => Self::CurrentThread,
            Self::Faults | Self::CurrentThread => Self::All,
        }
    }

    /// Short lowercase label for the modal header.
    pub fn label(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Faults => "faults",
            Self::CurrentThread => "this thread",
        }
    }
}

/// Whether [`NoticesDialog`] is viewing the live in-memory inbox or the
/// read-only durable JSONL journal loaded from disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NoticesViewMode {
    #[default]
    Inbox,
    Journal,
}

dialog_entity!(NoticesDialog, Notices, {
    /// Whether the focused notice's Level 2 detail view is open.
    detail: bool = false,
    /// Scroll offset inside the Level 2 detail view.
    detail_scroll: usize = 0,
    /// Active filter over the client-global notice inbox or journal.
    filter: NoticesFilter = NoticesFilter::All,
    /// Live inbox vs read-only durable journal view.
    mode: NoticesViewMode = NoticesViewMode::Inbox,
    /// Snapshot of recent durable journal entries loaded when entering
    /// [`NoticesViewMode::Journal`] so rendering stays pure (no disk I/O).
    journal_cache: Vec<nuo_view::model::log::SurfaceLine> = Vec::new(),
    /// Body height of the modal list or detail viewport.
    body_height: u16 = 0,
});

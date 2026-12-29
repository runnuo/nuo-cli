//! Project-level landing hero: brand wordmark, capability carousel, and
//! layered readiness / setup guidance.
//!
//! This surface belongs to the **project/workspace stage**, not the `Thread`
//! transcript stream: it renders while connecting, while the server initializes
//! or degrades, while a thread is preparing/resuming, or when the user lands in
//! a fresh workspace with no dialogue yet. It is painted directly by the stage
//! orchestrator (`draw_project_landing`) rather than short-circuiting inside
//! `draw_transcript`, so it never participates in transcript scroll, focus
//! wash, selection, or attribution logic.
//!
//! One renderer serves **two subjects**:
//!
//! - [`HeroSubject::Thread`] — a fresh thread's first frame;
//! - [`HeroSubject::Desk`] — the empty desk (`SceneKind::Home`), which stands on
//!   no thread and therefore teaches workspace verbs instead of composer verbs,
//!   and reports the threads it is not showing.
//!
//! The readiness ladder is shared and never differentiated by subject
//! //! a client whose server dies with no tab open must still say so.
//!
//! Beneath the wordmark the hero carries a **capability carousel**: one
//! durable capability hint at a time (`/fork`, history recall, `@` mentions,
//! …) rotating on a wall-clock cadence, one line at a time (no position
//! indicator — the copy is self-explaining). Actionable chord hints are
//! projected from the client's live keymap ([`CarouselKeys`]) rather than
//! hardcoded defaults, so user remappings and unbound commands stay honest.
//! A missing provider replaces the carousel with a pinned setup blocker —
//! nothing rotates until the blocker clears.
//!
//! The wordmark source is pluggable: a caller may pass user-supplied lines
//! (loaded from `$XDG_CONFIG_HOME/nuo-cli/logo.txt`); when absent the built-in
//! figlet wordmark is used. Either way the art is measured in **terminal
//! display columns** (`unicode_width`), clamped to [`MIN_LOGO_COLS`] ×
//! [`MIN_LOGO_ROWS`] ..= [`MAX_LOGO_COLS`] × [`MAX_LOGO_ROWS`], and only drawn
//! when it fits the viewport without wrapping or clipping ([`plan_hero`]).
use std::borrow::Cow;

use graticule_canvas::{
    Alignment, Frame, Paragraph, Rect, {Line, Span}, {Modifier, Style},
};
use nuo_ui_primitives::Theme;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// Hard width cap (in terminal display columns) for any logo line. A wider
/// line is truncated at a character boundary so it never exceeds this column
/// budget. 60 keeps comfortable side margins inside an 80-column terminal while
/// leaving room for the guidance line beneath.
pub const MAX_LOGO_COLS: usize = 60;

/// Hard height cap (in rows) for the logo block. More lines than this are
/// dropped from the bottom. 20 leaves the welcome screen readable on a
/// 24-row terminal even before vertical centering.
pub const MAX_LOGO_ROWS: usize = 20;

/// Hard width floor (in terminal display columns) for a logo that is allowed
/// to render. A mark narrower than this reads as noise rather than a wordmark,
/// so the hero drops the art entirely and shows the guidance line alone.
pub const MIN_LOGO_COLS: usize = 8;

/// Hard height floor (in rows) for a logo that is allowed to render. Below
/// this the art cannot carry a wordmark at a glance, so the hero drops it in
/// favour of the guidance line.
pub const MIN_LOGO_ROWS: usize = 3;

/// Blank rows inserted between the logo block and the guidance section when
/// both the logo and at least one guidance line are shown. Counted by
/// [`HeroLayout::total_rows`] so layout accounting always matches what is
/// painted.
pub const HERO_LOGO_GAP_ROWS: usize = 1;

/// How long one carousel page stays on screen before rotating to the next.
/// The index is derived from wall-clock elapsed time (`carousel_epoch`), so
/// the cadence stays constant regardless of how often the loop redraws.
pub const CAROUSEL_SLIDE_SECS: u64 = 8;

/// Live keybinding projection consumed by the landing capability carousel.
///
/// The shell builds this from its active `GlobalOverrides` and
/// `SurfaceOverrides` so remapped chords advertise accurately and unbound
/// commands never print dead keys (`[INV-HELP-04]`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CarouselKeys {
    /// Active chord(s) that open the Help dialog (default: `["F1", "Alt-h"]`).
    /// When empty, the help slide teaches `/help` instead.
    pub help: Vec<String>,
    /// Active chord for cross-session history recall (default: `Some("Ctrl-r")`).
    /// When `None`, the history recall slide is omitted.
    pub history_search: Option<String>,
    /// Active chord for the command palette (default: `Some("Alt-k")`).
    /// When `None`, the palette slide is omitted.
    pub command_palette: Option<String>,
    /// Active chord for `New Thread` (default: `Some("Alt-t")`).
    ///
    /// The desk has no composer, so this is the one verb that *makes* a subject;
    /// a remap must move the page that teaches it (`[INV-HOME-05]`).
    pub new_thread: Option<String>,
    /// Active chord for the session dashboard (default: `Some("Alt-0")`).
    ///
    /// On the desk this is the way back to everything that is still running,
    /// so the activity line names it and the carousel teaches it.
    pub dashboard: Option<String>,
}

impl Default for CarouselKeys {
    fn default() -> Self {
        Self {
            help: vec![
                nuo_ui_primitives::chord::Key::F1.display().to_string(),
                nuo_ui_primitives::chord::Key::ALT_H.display().to_string(),
            ],
            history_search: Some(nuo_ui_primitives::chord::Key::CTRL_R.display().to_string()),
            // `Key::alt('k')` rather than an `ALT_K` constant: the constant was
            // added by another lane and is not part of the published key set, so
            // naming it here would make this crate depend on an unpublished edit.
            command_palette: Some(
                nuo_ui_primitives::chord::Key::alt('k')
                    .display()
                    .to_string(),
            ),
            new_thread: Some(nuo_ui_primitives::chord::Key::ALT_T.display().to_string()),
            dashboard: Some(nuo_ui_primitives::chord::Key::ALT_0.display().to_string()),
        }
    }
}

/// The one page both subjects teach: where every shortcut is written down.
///
/// Stated once because it is the same fact on both surfaces — a thread's first
/// frame and the empty desk both need the discovery entrance, and two copies
/// would let one of them keep advertising a chord the user remapped away.
fn help_page(keys: &CarouselKeys) -> CarouselPage {
    use CarouselToken as Tok;
    let tokens = match keys.help.as_slice() {
        [] => vec![Tok::Key(Cow::Borrowed("/help"))],
        [one] => vec![Tok::Key(Cow::Owned(one.clone()))],
        [first, second, ..] => vec![
            Tok::Key(Cow::Owned(first.clone())),
            Tok::Text(" or "),
            Tok::Key(Cow::Owned(second.clone())),
        ],
    };
    CarouselPage {
        lead: "See every shortcut with ",
        tokens,
    }
}

/// Build the rotating capability pages for the **thread subject**: the verbs a
/// transcript with a composer can actually serve.
///
/// Every page teaches one durable capability in a single centered line. Pages
/// tied to a remappable chord read from `keys` so user keymap overrides are
/// reflected verbatim.
pub fn carousel_pages_with_keys(keys: &CarouselKeys) -> Vec<CarouselPage> {
    use CarouselToken as Tok;
    let mut pages = Vec::with_capacity(9);

    pages.push(CarouselPage {
        lead: "Send a message, or type ",
        tokens: vec![Tok::Key(Cow::Borrowed("/")), Tok::Text(" for commands")],
    });

    // Help discovery sits second so a first-time user meets it inside the
    // first minute. Honors user remaps and falls back to `/help` when unbound.
    pages.push(help_page(keys));

    pages.push(CarouselPage {
        lead: "Mid-round, ",
        tokens: vec![
            Tok::Key(Cow::Borrowed("Enter")),
            Tok::Text(" steers, "),
            Tok::Key(Cow::Borrowed("Tab")),
            Tok::Text(" queues"),
        ],
    });

    pages.push(CarouselPage {
        lead: "Branch thread into a new tab with ",
        tokens: vec![Tok::Key(Cow::Borrowed("/fork"))],
    });

    if let Some(ref chord) = keys.history_search
        && !chord.is_empty()
    {
        pages.push(CarouselPage {
            lead: "Recall past prompts with ",
            tokens: vec![Tok::Key(Cow::Owned(chord.clone()))],
        });
    }

    pages.push(CarouselPage {
        lead: "Switch models with ",
        tokens: vec![Tok::Key(Cow::Borrowed("/models"))],
    });

    pages.push(CarouselPage {
        lead: "Mention files with ",
        tokens: vec![Tok::Key(Cow::Borrowed("@")), Tok::Text(" — Tab completes")],
    });

    if let Some(ref chord) = keys.command_palette
        && !chord.is_empty()
    {
        pages.push(CarouselPage {
            lead: "Open the command palette with ",
            tokens: vec![Tok::Key(Cow::Owned(chord.clone()))],
        });
    }

    pages.push(CarouselPage {
        lead: "Jump between sessions with ",
        tokens: vec![Tok::Key(Cow::Borrowed("/sessions"))],
    });

    pages
}

/// Build the rotating capability pages for the **desk subject**.
///
/// This is the complement of [`carousel_pages_with_keys`], not a variant of it:
/// the desk has no composer, so *every* page about typing, steering, `/fork`,
/// `@`-mentions or `/models` is a claim about a surface that is not there
/// (`[INV-HOME-05]`). What is left is the set of verbs that need no thread.
pub fn desk_carousel_pages_with_keys(keys: &CarouselKeys) -> Vec<CarouselPage> {
    use CarouselToken as Tok;
    let mut pages = Vec::with_capacity(5);

    if let Some(ref chord) = keys.new_thread
        && !chord.is_empty()
    {
        pages.push(CarouselPage {
            lead: "Open a thread with ",
            tokens: vec![Tok::Key(Cow::Owned(chord.clone()))],
        });
    }

    if let Some(ref chord) = keys.dashboard
        && !chord.is_empty()
    {
        pages.push(CarouselPage {
            lead: "Find a running thread with ",
            tokens: vec![Tok::Key(Cow::Owned(chord.clone()))],
        });
    }

    pages.push(help_page(keys));

    if let Some(ref chord) = keys.command_palette
        && !chord.is_empty()
    {
        pages.push(CarouselPage {
            lead: "Open the command palette with ",
            tokens: vec![Tok::Key(Cow::Owned(chord.clone()))],
        });
    }

    pages
}

/// Convenience wrapper returning carousel pages for the default keymap.
pub fn carousel_pages() -> Vec<CarouselPage> {
    carousel_pages_with_keys(&CarouselKeys::default())
}

/// A styled token inside a carousel page: a keycap/command affordance or a
/// plain-text connective.
enum CarouselToken {
    /// Keycap / command / prefix affordance — rendered in the keycap style.
    Key(Cow<'static, str>),
    /// Plain connective text in the muted tone.
    Text(&'static str),
}

/// One page of the landing capability carousel.
pub struct CarouselPage {
    lead: &'static str,
    tokens: Vec<CarouselToken>,
}

impl CarouselPage {
    /// Render the page as one styled line: `lead tokens…` with the keycap
    /// tokens highlighted and connectives muted.
    fn line(&self, theme: &Theme) -> Line<'static> {
        let muted = Style::default().fg(theme.muted());
        let key_style = theme.keycap_style();
        let mut spans = vec![Span::styled(self.lead, muted)];
        for token in &self.tokens {
            match token {
                CarouselToken::Key(key) => spans.push(Span::styled(key.clone(), key_style)),
                CarouselToken::Text(text) => spans.push(Span::styled(*text, muted)),
            }
        }
        Line::from(spans)
    }

    /// Display width of the rendered line, used to keep default pages inside
    /// the minimum terminal width.
    #[cfg(test)]
    fn width(&self) -> usize {
        self.lead.width()
            + self
                .tokens
                .iter()
                .map(|token| match token {
                    CarouselToken::Key(key) => key.width(),
                    CarouselToken::Text(text) => text.width(),
                })
                .sum::<usize>()
    }
}

/// The built-in wordmark, rendered when no user logo is supplied (an 11-row
/// isometric 3D "nuo" banner).
/// 42 columns wide — compact enough to fit an 80-column terminal with room for
/// the guidance line beneath, while still reading as a logo at a glance.
const BUILTIN_LOGO: &[&str] = &[
    r#"      ___           ___           ___     "#,
    r#"     /\__\         /\__\         /\  \    "#,
    r#"    /::|  |       /:/  /        /::\  \   "#,
    r#"   /:|:|  |      /:/  /        /:/\:\  \  "#,
    r#"  /:/|:|  |__   /:/  /  ___   /:/  \:\  \ "#,
    r#" /:/ |:| /\__\ /:/__/  /\__\ /:/__/ \:\__\"#,
    r#" \/__|:|/:/  / \:\  \ /:/  / \:\  \ /:/  /"#,
    r#"     |:/:/  /   \:\  /:/  /   \:\  /:/  / "#,
    r#"     |::/  /     \:\/:/  /     \:\/:/  /  "#,
    r#"     /:/  /       \::/  /       \::/  /   "#,
    r#"     \/__/         \/__/         \/__/    "#,
];

/// Parse a raw logo file into a display-safe line vector, enforcing the
/// `MAX_LOGO_COLS` × `MAX_LOGO_ROWS` bounding box in terminal display columns:
///
/// - Lines are split on `\n`; trailing `\r` (CRLF files) is stripped.
/// - Tabs are expanded to 4 spaces so column width matches terminal cells.
/// - Each line is truncated to at most `MAX_LOGO_COLS` terminal display
///   columns (`unicode_width`), never splitting wide characters.
/// - Leading/trailing blank lines are dropped.
/// - At most `MAX_LOGO_ROWS` lines are kept (excess dropped from the bottom).
///
/// Returns `None` when the input yields no visible lines, so the caller falls
/// back to the built-in logo rather than rendering nothing.
pub fn parse_logo(raw: &str) -> Option<Vec<String>> {
    let mut lines: Vec<String> = raw
        .split('\n')
        .map(|l| l.trim_end_matches('\r').replace('\t', "    "))
        .map(|l| truncate_to_display_cols(&l, MAX_LOGO_COLS))
        .skip_while(|l| l.trim().is_empty())
        .collect();
    // Trim trailing blank lines.
    while lines.last().map(|l| l.trim().is_empty()).unwrap_or(false) {
        lines.pop();
    }
    lines.truncate(MAX_LOGO_ROWS);
    if lines.is_empty() { None } else { Some(lines) }
}

/// Truncate a string to at most `max_cols` terminal display columns without
/// appending an ellipsis (ASCII/Unicode logo art must clip cleanly at the
/// bounding box edge).
fn truncate_to_display_cols(s: &str, max_cols: usize) -> String {
    if s.width() <= max_cols {
        return s.to_string();
    }
    let mut out = String::new();
    let mut used = 0usize;
    for ch in s.chars() {
        let w = ch.width().unwrap_or(0);
        if used + w > max_cols {
            break;
        }
        out.push(ch);
        used += w;
    }
    out
}

/// How the landing hero lays itself out for a given viewport. Split out so the
/// renderer and any caller derive the exact same decision and row count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeroLayout {
    /// Whether the wordmark is shown. `false` means the hero carries the
    /// guidance section alone, vertically centred.
    pub show_logo: bool,
    /// Logo rows that will be drawn (0 when [`Self::show_logo`] is false).
    pub logo_rows: usize,
    /// Guidance rows beneath the logo (carousel page, blocker, or phase line).
    pub guidance_rows: usize,
}

impl HeroLayout {
    /// Total rows the hero occupies, including the gap only when both logo and
    /// guidance are present.
    pub fn total_rows(&self) -> usize {
        if self.show_logo {
            if self.guidance_rows > 0 {
                self.logo_rows + HERO_LOGO_GAP_ROWS + self.guidance_rows
            } else {
                self.logo_rows
            }
        } else {
            self.guidance_rows
        }
    }
}

/// Decide the hero layout for `area`.
///
/// The logo is shown only when it respects the [`MIN_LOGO_COLS`] ×
/// [`MIN_LOGO_ROWS`] floor **and** fits the available band without wrapping or
/// clipping: its display column width (`unicode_width`) must not exceed
/// `area.width`, and its height plus any gap plus the rows beneath it must not
/// exceed `area.height`. Otherwise the artwork is dropped and the rows beneath
/// are shown alone.
///
/// `subject` decides how many rows "beneath" means, because the desk reports an
/// activity line the thread does not: a preview computed for one subject must
/// never be used to place the other.
pub fn plan_hero(
    logo: &[&str],
    area: Rect,
    subject: HeroSubject,
    guidance: &LandingGuidance,
) -> HeroLayout {
    let activity_rows = match subject {
        HeroSubject::Thread => 0,
        HeroSubject::Desk(activity) => usize::from(!activity.is_quiet()),
    };
    let carousel_rows = if guidance.is_carousel() {
        CAROUSEL_LINES
    } else {
        0
    };
    // Blank separators: one between each non-empty group.
    let groups = usize::from(readiness_line_count(guidance) > 0)
        + usize::from(activity_rows > 0)
        + usize::from(carousel_rows > 0);
    let section_rows =
        readiness_line_count(guidance) + activity_rows + carousel_rows + groups.saturating_sub(1);
    plan_hero_rows(logo, area, section_rows)
}

/// [`plan_hero`] for an already-built section: the draw path knows its exact
/// row count, so it cannot disagree with itself the way a second counter can.
fn plan_hero_rows(logo: &[&str], area: Rect, section_rows: usize) -> HeroLayout {
    let logo_rows = logo.len();
    let logo_cols = logo.iter().map(|l| l.width()).max().unwrap_or(0);
    let gap_rows = if section_rows > 0 {
        HERO_LOGO_GAP_ROWS
    } else {
        0
    };
    let fits = !logo.is_empty()
        && logo_cols >= MIN_LOGO_COLS
        && logo_rows >= MIN_LOGO_ROWS
        && logo_cols <= area.width as usize
        && logo_rows + gap_rows + section_rows <= area.height as usize;
    HeroLayout {
        show_logo: fits,
        logo_rows: if fits { logo_rows } else { 0 },
        guidance_rows: section_rows,
    }
}

/// Which guidance variant the project-level landing hero shows beneath the
/// wordmark.
///
/// Priority (highest wins):
/// 1. Client transport link readiness (`Connecting` / `Reconnecting` / `QuietWait`)
/// 2. Server lifecycle readiness (`ServerPhase::Initializing` / `Draining` / `Failed`)
/// 3. Thread attachment readiness (`ResumingThread` / `ThreadPhase`)
/// 4. Project-level setup blocker (`NeedsProvider`)
/// 5. Project-level rotating capability tour (`Tour`)
///
/// The app shell selects the variant; the view layer owns the copy and styling.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum LandingGuidance {
    /// The rotating tour: the capability carousel alone.
    #[default]
    Tour,
    /// No usable LLM provider is configured. Steers the user to Connections
    /// before they type. Stays pinned instead of rotating.
    NeedsProvider,
    /// Transient sub-120ms startup/prepare window ( `[INV-SRVPHASE-05]`):
    /// renders only the calm logo with no status subtitle so fast warm connects
    /// and thread switches never flash intermediate labels.
    QuietWait,
    /// Client transport layer is discovering, spawning, connecting, or
    /// reconnecting to the Nuo server ( `[INV-SRVPHASE-05]`).
    Connecting { label: String },
    /// The Nuo server itself is not yet `Ready` (initializing, draining, or
    /// failed) — rendered from the server-attested [`nuo_protocol::ServerPhase`]
    /// ( `[INV-SRVPHASE-01]`, `[INV-SRVPHASE-05]`).
    ServerPhase(nuo_protocol::ServerPhase),
    /// The user explicitly initiated switching to or resuming an existing
    /// thread (holds its short ID) alongside the server-attested phase so real
    /// assembly stages stay visible instead of being masked.
    ResumingThread {
        short_id: String,
        phase: nuo_protocol::ThreadPhase,
    },
    /// The foreground thread is not yet `Ready` — render the exact
    /// server-attested lifecycle phase or assembly failure.
    ThreadPhase(nuo_protocol::ThreadPhase),
}

impl LandingGuidance {
    /// Whether this variant actively rotates capability carousel pages.
    ///
    /// Used by the event loop to gate the 8-second carousel wake timer so
    /// static blockers and readiness phases never trigger redundant redraws.
    pub fn is_carousel(&self) -> bool {
        matches!(self, Self::Tour)
    }
}

fn prepare_stage_label(stage: nuo_protocol::PrepareStage) -> &'static str {
    match stage {
        nuo_protocol::PrepareStage::Thread => "thread store",
        nuo_protocol::PrepareStage::Provider => "provider",
        nuo_protocol::PrepareStage::Skills => "skills",
        nuo_protocol::PrepareStage::Hooks => "hooks",
    }
}

fn server_init_stage_label(stage: nuo_protocol::ServerInitStage) -> &'static str {
    match stage {
        nuo_protocol::ServerInitStage::Storage => "storage",
        nuo_protocol::ServerInitStage::Runtime => "runtime",
    }
}

fn unix_now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn format_elapsed_suffix(started_at_ms: Option<u64>, now_ms: u64) -> String {
    let Some(started) = started_at_ms else {
        return String::new();
    };
    let secs = now_ms.saturating_sub(started) / 1000;
    if secs < 2 {
        String::new()
    } else {
        format!(" ({secs}s)")
    }
}

/// Format an optional [`nuo_protocol::StorageInitDetail`] as a concise lowercase
/// phrase for status bars and CLI progress lines.
pub fn storage_init_detail_label(detail: &nuo_protocol::StorageInitDetail) -> String {
    match detail {
        nuo_protocol::StorageInitDetail::BackingUp { target_version } => {
            format!("backing up database before v{target_version}")
        }
        nuo_protocol::StorageInitDetail::Migrating { step, total, name } => {
            format!("migrating database ({step}/{total}  {name})")
        }
        nuo_protocol::StorageInitDetail::Verifying => "verifying database integrity".to_string(),
    }
}

/// Concise, lowercase status-bar label for a non-`Ready` [`nuo_protocol::ServerPhase`]
/// ( `[INV-SRVPHASE-05]` `[INV-SRVPHASE-07]`).
///
/// Returns `None` once the server is [`nuo_protocol::ServerPhase::Ready`].
pub fn server_phase_status(phase: &nuo_protocol::ServerPhase) -> Option<String> {
    server_phase_status_at(phase, unix_now_ms())
}

/// Deterministic variant of [`server_phase_status`] taking an explicit `now_ms`.
pub fn server_phase_status_at(phase: &nuo_protocol::ServerPhase, now_ms: u64) -> Option<String> {
    match phase {
        nuo_protocol::ServerPhase::Initializing {
            stage,
            detail,
            started_at_ms,
        } => {
            let suffix = format_elapsed_suffix(*started_at_ms, now_ms);
            let label = match detail {
                Some(detail) => format!("{}…{suffix}", storage_init_detail_label(detail)),
                None => format!(
                    "initializing server  {}…{suffix}",
                    server_init_stage_label(*stage)
                ),
            };
            Some(label)
        }
        nuo_protocol::ServerPhase::Ready => None,
        nuo_protocol::ServerPhase::Reloading => Some("reloading server…".to_string()),
        nuo_protocol::ServerPhase::Draining { .. } => Some("server shutting down…".to_string()),
        nuo_protocol::ServerPhase::Failed { .. } => Some("server startup failed".to_string()),
    }
}

/// Concise, lowercase status-bar label for a non-`Ready` [`nuo_protocol::ThreadPhase`].
///
/// Returns `None` once the thread is [`nuo_protocol::ThreadPhase::Ready`].
pub fn thread_phase_status(phase: &nuo_protocol::ThreadPhase) -> Option<&'static str> {
    match phase {
        nuo_protocol::ThreadPhase::Preparing { stage } => Some(match stage {
            nuo_protocol::PrepareStage::Thread => "preparing  thread store…",
            nuo_protocol::PrepareStage::Provider => "preparing  provider…",
            nuo_protocol::PrepareStage::Skills => "preparing  skills…",
            nuo_protocol::PrepareStage::Hooks => "preparing  hooks…",
        }),
        nuo_protocol::ThreadPhase::Ready => None,
        nuo_protocol::ThreadPhase::Failed { .. } => Some("thread setup failed"),
    }
}

/// Concise, lowercase status-bar label when the user is explicitly resuming or
/// switching to `short_id`, composed with the server-attested [`nuo_protocol::ThreadPhase`]
/// so real preparation stages remain visible.
pub fn resuming_thread_status(short_id: &str, phase: &nuo_protocol::ThreadPhase) -> String {
    match phase {
        nuo_protocol::ThreadPhase::Preparing { stage } => {
            format!(
                "resuming {short_id}  preparing {}…",
                prepare_stage_label(*stage)
            )
        }
        nuo_protocol::ThreadPhase::Failed { .. } => "thread setup failed".to_string(),
        nuo_protocol::ThreadPhase::Ready => format!("resuming thread {short_id}…"),
    }
}

/// Number of text lines the **readiness** group renders beneath the logo.
///
/// The rotating capability carousel is no longer counted here: it is its own
/// group ([`HeroSubject`]), because the desk also has a group the thread does
/// not (its activity summary) and folding all three into one counter is what
/// let the row arithmetic drift from the painted rows.
///
/// Every rendered line is clamped to `max_width` display columns by
/// [`truncate_line_to_width`], so this count is guaranteed to match the painted
/// row count even at `MIN_TERMINAL_COLS`.
fn readiness_line_count(guidance: &LandingGuidance) -> usize {
    match guidance {
        LandingGuidance::Tour => 0,
        LandingGuidance::NeedsProvider => 2,
        LandingGuidance::QuietWait => 0,
        LandingGuidance::Connecting { .. } => 1,
        LandingGuidance::ServerPhase(nuo_protocol::ServerPhase::Failed { message, .. }) => {
            if message.trim().is_empty() {
                1
            } else {
                2
            }
        }
        LandingGuidance::ServerPhase(nuo_protocol::ServerPhase::Ready) => 0,
        LandingGuidance::ServerPhase(_) => 1,
        LandingGuidance::ResumingThread {
            phase: nuo_protocol::ThreadPhase::Failed { message, .. },
            ..
        }
        | LandingGuidance::ThreadPhase(nuo_protocol::ThreadPhase::Failed { message, .. }) => {
            if message.trim().is_empty() {
                1
            } else {
                2
            }
        }
        LandingGuidance::ResumingThread { .. } => 1,
        LandingGuidance::ThreadPhase(phase) => {
            usize::from(*phase != nuo_protocol::ThreadPhase::Ready)
        }
    }
}

/// Rows the carousel itself renders beneath the logo: the current page line.
const CAROUSEL_LINES: usize = 1;

/// What the empty desk has to report about the threads it is *not* showing
/// ( `[INV-HOME-05]`).
///
/// The tab strip is where `Attention` / `Running` / `Failed` are painted, so a
/// client that closes its last tab would otherwise lose the only surface on
/// which a background thread can ask for a human. These three counts are that
/// surface's replacement, read from the monitor projection — never from
/// per-tab state, because there are no tabs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HomeActivity {
    /// Threads blocked on a human: approval, question, or stdin.
    pub attention: usize,
    /// Threads executing a round right now.
    pub running: usize,
    /// Threads whose last round failed.
    pub failed: usize,
}

impl HomeActivity {
    /// Whether the desk has something to report at all.
    pub fn is_quiet(&self) -> bool {
        self.attention == 0 && self.running == 0 && self.failed == 0
    }
}

/// Which subject the hero stands on.
///
/// The readiness ladder is shared; the *subject* is what the hero may claim
/// about the surface beneath it. Two variants, so "a thread hero that also
/// counts background threads" is not a representable state.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum HeroSubject {
    /// A thread's first frame: the carousel teaches the chat's own verbs.
    #[default]
    Thread,
    /// The empty desk: it teaches workspace verbs and reports the
    /// fleet subset that is doing something.
    Desk(HomeActivity),
}

impl HeroSubject {
    /// The capability pages this subject rotates.
    pub fn pages(self, keys: &CarouselKeys) -> Vec<CarouselPage> {
        match self {
            Self::Thread => carousel_pages_with_keys(keys),
            Self::Desk(_) => desk_carousel_pages_with_keys(keys),
        }
    }

    /// Resolve the carousel page index for a wall-clock `elapsed_ms`.
    pub fn page_for(self, elapsed_ms: u128, keys: &CarouselKeys) -> usize {
        carousel_page_for_count(elapsed_ms, self.pages(keys).len())
    }
}

/// Resolve the carousel page index for a wall-clock `elapsed_ms` given the
/// number of active pages.
pub fn carousel_page_for_count(elapsed_ms: u128, page_count: usize) -> usize {
    let pages = page_count.max(1);
    ((elapsed_ms / (CAROUSEL_SLIDE_SECS as u128 * 1000)) as usize) % pages
}

/// Build the carousel block for page `index` using `keys`.
fn carousel_lines(
    index: usize,
    subject: HeroSubject,
    keys: &CarouselKeys,
    theme: &Theme,
) -> Vec<Line<'static>> {
    let pages = subject.pages(keys);
    let index = index.min(pages.len().saturating_sub(1));
    vec![pages[index].line(theme)]
}

/// The desk's activity line: what is happening where the user cannot see it.
///
/// Peer counts are joined by a two-column gap (`JOIN_ENUMERATE_COLS`), never a
/// glyph; the chord that opens the dashboard is appended as a *cause* clause
/// behind an em dash, resolved from the live keymap so a remap moves it.
fn activity_line(
    activity: HomeActivity,
    keys: &CarouselKeys,
    theme: &Theme,
) -> Option<Line<'static>> {
    if activity.is_quiet() {
        return None;
    }
    let warn = Style::default().fg(theme.warn());
    let info = Style::default().fg(theme.info());
    let err = Style::default().fg(theme.err());
    let muted = Style::default().fg(theme.muted());
    let key_style = theme.keycap_style();

    // Most urgent first: a thread waiting on a human blocks forever until it
    // is seen, and a failure is only interesting once nothing is waiting.
    let mut clauses: Vec<(String, Style)> = Vec::with_capacity(3);
    if activity.attention > 0 {
        clauses.push((format!("{} waiting on you", activity.attention), warn));
    }
    if activity.running > 0 {
        clauses.push((format!("{} running", activity.running), info));
    }
    if activity.failed > 0 {
        clauses.push((format!("{} failed", activity.failed), err));
    }

    let mut spans: Vec<Span<'static>> = Vec::with_capacity(clauses.len() * 2 + 3);
    for (index, (text, style)) in clauses.into_iter().enumerate() {
        if index > 0 {
            spans.push(Span::styled(
                " ".repeat(nuo_ui_primitives::design::JOIN_ENUMERATE_COLS),
                muted,
            ));
        }
        spans.push(Span::styled(text, style));
    }
    if let Some(ref chord) = keys.dashboard
        && !chord.is_empty()
        && activity.attention > 0
    {
        // Only the blocking count earns a chord: "running" needs no action, and
        // a failure is reachable from the dashboard the classroom page below
        // already teaches.
        spans.push(Span::styled(" — ", muted));
        spans.push(Span::styled(chord.clone(), key_style));
    }
    Some(Line::from(spans))
}

/// Truncate a styled [`Line`] to at most `max_cols` terminal display columns,
/// preserving span styles and appending `…` when characters are dropped so
/// guidance lines never wrap or clip silently at the viewport edge.
fn truncate_line_to_width(line: Line<'static>, max_cols: usize) -> Line<'static> {
    if max_cols == 0 {
        return Line::raw("");
    }
    let total_width: usize = line.spans.iter().map(|s| s.content.width()).sum();
    if total_width <= max_cols {
        return line;
    }
    if max_cols == 1 {
        let style = line.spans.first().map(|s| s.style).unwrap_or_default();
        return Line::from(vec![Span::styled("…", style)]);
    }
    let budget = max_cols - 1;
    let mut out_spans: Vec<Span<'static>> = Vec::with_capacity(line.spans.len() + 1);
    let mut used = 0usize;
    let mut last_style = Style::default();
    for span in line.spans {
        last_style = span.style;
        let span_width = span.content.width();
        if used + span_width <= budget {
            out_spans.push(span);
            used += span_width;
            continue;
        }
        let mut partial = String::new();
        for ch in span.content.chars() {
            let w = ch.width().unwrap_or(0);
            if used + w > budget {
                break;
            }
            partial.push(ch);
            used += w;
        }
        let trimmed = partial.trim_end();
        if !trimmed.is_empty() {
            out_spans.push(Span::styled(trimmed.to_string(), span.style));
        }
        break;
    }
    // Trim trailing whitespace on the last kept span before appending `…`.
    while let Some(last) = out_spans.last_mut() {
        let trimmed = last.content.trim_end();
        if trimmed.is_empty() {
            out_spans.pop();
        } else {
            if trimmed.len() != last.content.len() {
                last.content = Cow::Owned(trimmed.to_string());
            }
            last_style = last.style;
            break;
        }
    }
    out_spans.push(Span::styled("…", last_style));
    Line::from(out_spans)
}

fn failed_phase_lines(message: &str, err: Style, muted: Style) -> Vec<Line<'static>> {
    let mut lines = vec![Line::from(vec![Span::styled("Thread setup failed.", err)])];
    let detail = message.lines().next().unwrap_or("").trim();
    if !detail.is_empty() {
        lines.push(Line::from(vec![Span::styled(detail.to_string(), muted)]));
    }
    lines
}

/// Build the styled, width-clamped **readiness** lines (never the carousel).
///
/// `Ready` guidances yield nothing here: the carousel is its own group, so the
/// hero composes readiness + activity + carousel as three independent rows and
/// none of them can silently stand in for another.
fn readiness_section(
    guidance: LandingGuidance,
    palette: Option<&str>,
    max_width: usize,
    theme: &Theme,
) -> Vec<Line<'static>> {
    let muted = Style::default().fg(theme.muted());
    let info = Style::default().fg(theme.info());
    let warn = Style::default().fg(theme.warn());
    let err = Style::default().fg(theme.err());
    let raw_lines = match guidance {
        LandingGuidance::Tour => Vec::new(),
        LandingGuidance::NeedsProvider => vec![
            Line::from(vec![Span::styled(
                "No LLM provider is configured yet.",
                warn,
            )]),
            Line::from(vec![Span::styled(
                format!("{} → Connections → Add", palette.unwrap_or("Commands")),
                info,
            )]),
        ],
        LandingGuidance::QuietWait => Vec::new(),
        LandingGuidance::Connecting { label } => vec![Line::from(vec![Span::styled(label, muted)])],
        LandingGuidance::ServerPhase(phase) => match phase {
            nuo_protocol::ServerPhase::Initializing {
                stage,
                detail,
                started_at_ms,
            } => {
                let elapsed = format_elapsed_suffix(started_at_ms, unix_now_ms());
                match detail {
                    Some(detail) => {
                        let text = format!(
                            "Initializing Nuo server  {}…{elapsed}",
                            storage_init_detail_label(&detail)
                        );
                        vec![Line::from(vec![Span::styled(text, info)])]
                    }
                    None => {
                        let tail = format!("…{elapsed}");
                        vec![Line::from(vec![
                            Span::styled("Initializing Nuo server  ", muted),
                            Span::styled(server_init_stage_label(stage), info),
                            Span::styled(tail, muted),
                        ])]
                    }
                }
            }
            nuo_protocol::ServerPhase::Reloading => vec![Line::from(vec![Span::styled(
                "Reloading Nuo server…",
                muted,
            )])],
            nuo_protocol::ServerPhase::Draining { reason } => {
                let text = match reason.as_deref().map(str::trim).filter(|r| !r.is_empty()) {
                    Some(r) => format!("Nuo server is shutting down ({r})…"),
                    None => "Nuo server is shutting down…".to_string(),
                };
                vec![Line::from(vec![Span::styled(text, warn)])]
            }
            nuo_protocol::ServerPhase::Failed { message, .. } => {
                let mut lines = vec![Line::from(vec![Span::styled(
                    "Nuo server startup failed.",
                    err,
                )])];
                let detail = message.lines().next().unwrap_or("").trim();
                if !detail.is_empty() {
                    lines.push(Line::from(vec![Span::styled(detail.to_string(), muted)]));
                }
                lines
            }
            nuo_protocol::ServerPhase::Ready => Vec::new(),
        },
        LandingGuidance::ResumingThread { short_id, phase } => match phase {
            nuo_protocol::ThreadPhase::Preparing { stage } => vec![Line::from(vec![
                Span::styled("Resuming ", muted),
                Span::styled(short_id, info),
                Span::styled("  preparing ", muted),
                Span::styled(prepare_stage_label(stage), info),
                Span::styled("…", muted),
            ])],
            nuo_protocol::ThreadPhase::Failed { message, .. } => {
                failed_phase_lines(&message, err, muted)
            }
            nuo_protocol::ThreadPhase::Ready => vec![Line::from(vec![
                Span::styled("Resuming thread ", muted),
                Span::styled(short_id, info),
                Span::styled("…", muted),
            ])],
        },
        LandingGuidance::ThreadPhase(phase) => match phase {
            nuo_protocol::ThreadPhase::Preparing { stage } => vec![Line::from(vec![
                Span::styled("Preparing ", muted),
                Span::styled(prepare_stage_label(stage), info),
                Span::styled("…", muted),
            ])],
            nuo_protocol::ThreadPhase::Failed { message, .. } => {
                failed_phase_lines(&message, err, muted)
            }
            nuo_protocol::ThreadPhase::Ready => Vec::new(),
        },
    };
    raw_lines
        .into_iter()
        .map(|line| truncate_line_to_width(line, max_width))
        .collect()
}

/// Everything [`draw_landing_hero`] needs. A struct rather than seven positional
/// arguments, because two of them (`subject` and `guidance`) are the pair whose
/// confusion this ADR exists to prevent.
pub struct HeroProps<'a> {
    /// A caller-supplied wordmark (from `$XDG_CONFIG_HOME/nuo-cli/logo.txt`), when
    /// present; absent means the built-in figure.
    pub logo: Option<&'a [String]>,
    /// What the hero may claim about the surface beneath it.
    pub subject: HeroSubject,
    /// The shared readiness ladder. Never differentiated by subject.
    pub guidance: LandingGuidance,
    /// Which carousel page the ready state rotates to.
    pub carousel_index: usize,
    /// The live chord projection the carousel and the activity line read.
    pub carousel_keys: &'a CarouselKeys,
}

/// Compose the rows beneath the wordmark: readiness, then (on the desk) the
/// activity summary, then the capability carousel.
///
/// Three independent groups in reading order, each empty when it has nothing to
/// say. The carousel is suppressed whenever the readiness ladder is not `Ready`
/// — a chord advertised over a server that is still starting is a claim the
/// client cannot keep.
///
/// The single builder: the draw path and [`plan_hero`] must never count rows
/// from two different formulas, so the count is asserted equal in tests.
fn hero_section(
    subject: HeroSubject,
    guidance: &LandingGuidance,
    carousel_index: usize,
    keys: &CarouselKeys,
    max_width: usize,
    theme: &Theme,
) -> Vec<Line<'static>> {
    let mut section = readiness_section(
        guidance.clone(),
        keys.command_palette.as_deref(),
        max_width,
        theme,
    );
    if let HeroSubject::Desk(activity) = subject
        && let Some(line) = activity_line(activity, keys, theme)
    {
        if !section.is_empty() {
            section.push(Line::raw(""));
        }
        section.push(truncate_line_to_width(line, max_width));
    }
    if guidance.is_carousel() {
        if !section.is_empty() {
            section.push(Line::raw(""));
        }
        section.extend(
            carousel_lines(carousel_index, subject, keys, theme)
                .into_iter()
                .map(|line| truncate_line_to_width(line, max_width)),
        );
    }
    section
}

/// Draw the project-level landing hero centered in `area`, returning the
/// exact number of rows painted. Paints nothing outside `area`.
///
/// One renderer serves both subjects: a fresh thread's first frame
/// and the empty desk are the same project stage, so the wordmark, its clamping,
/// the centering rule, and the readiness copy cannot drift between them.
pub fn draw_landing_hero(
    frame: &mut Frame,
    area: Rect,
    props: HeroProps<'_>,
    theme: &Theme,
) -> usize {
    let HeroProps {
        logo,
        subject,
        guidance,
        carousel_index,
        carousel_keys,
    } = props;
    let user_clamped: Option<Vec<String>> =
        logo.map(|lines| parse_logo(&lines.join("\n")).unwrap_or_default());
    let logo_refs: Vec<&str> = if let Some(ref clamped) = user_clamped {
        if !clamped.is_empty() {
            clamped.iter().map(String::as_str).collect()
        } else {
            BUILTIN_LOGO.to_vec()
        }
    } else {
        BUILTIN_LOGO.to_vec()
    };

    let logo_fg = theme.brand();
    let logo_style = Style::default().fg(logo_fg).add_modifier(Modifier::BOLD);

    let max_guidance_width = area.width.saturating_sub(2) as usize;
    let section = hero_section(
        subject,
        &guidance,
        carousel_index,
        carousel_keys,
        max_guidance_width,
        theme,
    );
    let plan = plan_hero_rows(&logo_refs, area, section.len());

    let mut lines: Vec<Line> = Vec::with_capacity(plan.total_rows());
    if plan.show_logo {
        for row in &logo_refs[..plan.logo_rows] {
            lines.push(Line::from(vec![Span::styled(*row, logo_style)]));
        }
        if !section.is_empty() {
            lines.push(Line::raw(""));
        }
    }
    lines.extend(section);

    let rendered = lines.len();
    if rendered == 0 {
        return 0;
    }
    let slack = area.height.saturating_sub(rendered as u16) / 2;
    let top = area.y + slack;

    let mut para = Paragraph::new(lines).alignment(Alignment::Center);
    frame.render_widget(
        &mut para,
        Rect::new(area.x, top, area.width, area.height - slack),
    );
    rendered
}

/// One interactive launch option displayed beneath the wordmark on a Blank Tab.
#[derive(Debug, Clone, Copy)]
pub struct BlankOption<'a> {
    /// Quick-select digit (`"1"`..=`"4"`).
    pub key: &'a str,
    /// Primary action label (`"Start conversation"`, `"Threads"`, `"Settings"`, `"Help"`).
    pub title: &'a str,
    /// Secondary peer description / dynamic last-mode summary.
    pub detail: &'a str,
    /// Right-aligned live shortcut hint (`"Enter"`, `"Alt-s"`, `"Alt-,"`, `"F1"`).
    pub shortcut: Option<&'a str>,
}

/// Props for painting the browser-style Blank Tab body: wordmark, optional
/// readiness/fleet status, and the centered interactive options list.
pub struct BlankLandingProps<'a> {
    pub logo: Option<&'a [String]>,
    pub guidance: LandingGuidance,
    pub activity: HomeActivity,
    pub carousel_keys: &'a CarouselKeys,
    pub options: &'a [BlankOption<'a>],
    pub selected: usize,
    pub hovered: Option<usize>,
}

/// Maximum column width of the Blank Tab's centered option list. Keeps the
/// rows tight and scannable on ultrawide terminals while shrinking gracefully
/// down to `MIN_TERMINAL_COLS`.
const BLANK_MENU_MAX_WIDTH: usize = 68;

/// Paint the Blank Tab landing body centered in `area` and return the exact
/// `(option_index, Rect)` hit targets for every rendered menu row.
pub fn draw_blank_landing(
    frame: &mut Frame,
    area: Rect,
    props: BlankLandingProps<'_>,
    theme: &Theme,
) -> Vec<(usize, Rect)> {
    let BlankLandingProps {
        logo,
        guidance,
        activity,
        carousel_keys,
        options,
        selected,
        hovered,
    } = props;
    if area.width == 0 || area.height == 0 {
        return Vec::new();
    }

    let user_clamped: Option<Vec<String>> =
        logo.map(|lines| parse_logo(&lines.join("\n")).unwrap_or_default());
    let logo_refs: Vec<&str> = if let Some(ref clamped) = user_clamped {
        if !clamped.is_empty() {
            clamped.iter().map(String::as_str).collect()
        } else {
            BUILTIN_LOGO.to_vec()
        }
    } else {
        BUILTIN_LOGO.to_vec()
    };

    let max_width = area.width.saturating_sub(2) as usize;
    let mut status_lines = readiness_section(
        guidance,
        carousel_keys.command_palette.as_deref(),
        max_width,
        theme,
    );
    if let Some(line) = activity_line(activity, carousel_keys, theme) {
        if !status_lines.is_empty() {
            status_lines.push(Line::raw(""));
        }
        status_lines.push(truncate_line_to_width(line, max_width));
    }

    let status_rows = status_lines.len();
    let menu_rows = options.len();
    let status_menu_gap = usize::from(status_rows > 0 && menu_rows > 0);
    let below_logo_rows = status_rows + status_menu_gap + menu_rows;
    let plan = plan_hero_rows(&logo_refs, area, below_logo_rows);

    let total_rows = plan.total_rows();
    if total_rows == 0 {
        return Vec::new();
    }
    let slack = area.height.saturating_sub(total_rows as u16) / 2;
    let mut y = area.y.saturating_add(slack);

    let logo_style = Style::default()
        .fg(theme.brand())
        .add_modifier(Modifier::BOLD);
    if plan.show_logo {
        let logo_lines: Vec<Line> = logo_refs[..plan.logo_rows]
            .iter()
            .map(|row| Line::from(vec![Span::styled(*row, logo_style)]))
            .collect();
        let h = (plan.logo_rows as u16).min(area.bottom().saturating_sub(y));
        if h > 0 {
            let mut para = Paragraph::new(logo_lines).alignment(Alignment::Center);
            frame.render_widget(&mut para, Rect::new(area.x, y, area.width, h));
            y = y.saturating_add(h);
        }
        if below_logo_rows > 0 {
            y = y.saturating_add(HERO_LOGO_GAP_ROWS as u16);
        }
    }

    if !status_lines.is_empty() && y < area.bottom() {
        let h = (status_lines.len() as u16).min(area.bottom().saturating_sub(y));
        if h > 0 {
            let mut para = Paragraph::new(status_lines).alignment(Alignment::Center);
            frame.render_widget(&mut para, Rect::new(area.x, y, area.width, h));
            y = y.saturating_add(h);
        }
        if menu_rows > 0 {
            y = y.saturating_add(1);
        }
    }

    if options.is_empty() || y >= area.bottom() {
        return Vec::new();
    }

    let menu_w = max_width.clamp(1, BLANK_MENU_MAX_WIDTH);
    let menu_x = area
        .x
        .saturating_add((area.width as usize).saturating_sub(menu_w) as u16 / 2);

    // Measure column widths so all four options align vertically.
    let key_col_w = options.iter().map(|opt| opt.key.width()).max().unwrap_or(1);
    let title_col_w = options
        .iter()
        .map(|opt| opt.title.width())
        .max()
        .unwrap_or(0);
    let shortcut_col_w = options
        .iter()
        .filter_map(|opt| opt.shortcut.map(UnicodeWidthStr::width))
        .max()
        .unwrap_or(0);

    let gap = nuo_ui_primitives::design::JOIN_ENUMERATE_COLS;
    // Left gutter: `" › "` (3 cols) or `"   "` (3 cols) plus trailing 1 col pad.
    const LEAD_COLS: usize = 3;
    const TRAIL_COLS: usize = 1;
    let base_prefix = LEAD_COLS + key_col_w + gap + title_col_w;
    let show_shortcut =
        shortcut_col_w > 0 && base_prefix + gap + shortcut_col_w + TRAIL_COLS + 8 <= menu_w;
    let right_reserve = if show_shortcut {
        gap + shortcut_col_w + TRAIL_COLS
    } else {
        TRAIL_COLS
    };
    let detail_budget = menu_w.saturating_sub(base_prefix + gap + right_reserve);
    let show_detail = detail_budget >= 6;
    let chromatic = theme.elevation.is_chromatic();

    let mut rects = Vec::with_capacity(options.len());
    for (idx, opt) in options.iter().enumerate() {
        if y >= area.bottom() {
            break;
        }
        let is_selected = idx == selected;
        let is_hovered = hovered == Some(idx) && !is_selected;
        let row_bg = if !chromatic {
            None
        } else if is_selected {
            Some(theme.selected_bg)
        } else if is_hovered {
            Some(theme.tabbar_hover_bg())
        } else {
            None
        };
        let mut fill = Style::default();
        if let Some(bg) = row_bg {
            fill = fill.bg(bg);
        }
        if !chromatic && is_selected {
            fill = fill.add_modifier(Modifier::REVERSE);
        }

        let marker = if is_selected { " › " } else { "   " };
        let marker_style = if is_selected {
            fill.fg(theme.brand()).add_modifier(Modifier::BOLD)
        } else {
            fill.fg(theme.muted())
        };
        let key_style = if is_selected {
            fill.fg(theme.keycap_accent()).add_modifier(Modifier::BOLD)
        } else {
            fill.fg(theme.keycap_accent())
        };
        let title_style = if is_selected {
            fill.fg(theme.heading()).add_modifier(Modifier::BOLD)
        } else if is_hovered {
            fill.fg(theme.fg()).add_modifier(Modifier::BOLD)
        } else {
            fill.fg(theme.fg())
        };
        let detail_style = if is_selected {
            fill.fg(theme.fg())
        } else {
            fill.fg(theme.muted())
        };
        let shortcut_style = if is_selected {
            fill.fg(theme.keycap_accent())
        } else {
            fill.fg(theme.muted())
        };

        let mut spans: Vec<Span<'static>> = Vec::with_capacity(9);
        let mut used = 0usize;

        spans.push(Span::styled(marker.to_string(), marker_style));
        used += LEAD_COLS;

        let key_pad = key_col_w.saturating_sub(opt.key.width());
        spans.push(Span::styled(
            format!("{}{}", opt.key, " ".repeat(key_pad)),
            key_style,
        ));
        used += key_col_w;

        spans.push(Span::styled(" ".repeat(gap), fill));
        used += gap;

        let title_budget = menu_w.saturating_sub(used + TRAIL_COLS).max(1);
        let fitted_title = fit_text_cols(opt.title, title_budget, theme.glyphs.ellipsis);
        let fitted_title_w = fitted_title.width();
        spans.push(Span::styled(fitted_title, title_style));
        used += fitted_title_w;

        if show_detail && !opt.detail.is_empty() {
            let title_pad = title_col_w.saturating_sub(fitted_title_w);
            if title_pad > 0 {
                spans.push(Span::styled(" ".repeat(title_pad), fill));
                used += title_pad;
            }
            spans.push(Span::styled(" ".repeat(gap), fill));
            used += gap;
            let fitted_detail = fit_text_cols(opt.detail, detail_budget, theme.glyphs.ellipsis);
            let fitted_detail_w = fitted_detail.width();
            spans.push(Span::styled(fitted_detail, detail_style));
            used += fitted_detail_w;
        }

        if show_shortcut {
            let sc = opt.shortcut.unwrap_or("");
            let sc_w = sc.width();
            let pad = menu_w.saturating_sub(used + sc_w + TRAIL_COLS);
            if pad > 0 {
                spans.push(Span::styled(" ".repeat(pad), fill));
                used += pad;
            }
            if !sc.is_empty() {
                spans.push(Span::styled(sc.to_string(), shortcut_style));
                used += sc_w;
            }
        }

        let tail = menu_w.saturating_sub(used);
        if tail > 0 {
            spans.push(Span::styled(" ".repeat(tail), fill));
        }

        let row_rect = Rect::new(menu_x, y, menu_w as u16, 1);
        frame.render_widget(&mut Paragraph::new(Line::from(spans)).style(fill), row_rect);
        rects.push((idx, row_rect));
        y = y.saturating_add(1);
    }

    rects
}

fn fit_text_cols(text: &str, budget: usize, ellipsis: &str) -> String {
    if text.width() <= budget {
        return text.to_string();
    }
    let ell_w = ellipsis.width();
    if budget <= ell_w {
        return ellipsis.chars().take(budget).collect();
    }
    let limit = budget - ell_w;
    let mut out = String::new();
    let mut used = 0usize;
    for ch in text.chars() {
        let w = ch.width().unwrap_or(0);
        if used + w > limit {
            break;
        }
        out.push(ch);
        used += w;
    }
    let trimmed = out.trim_end();
    format!("{trimmed}{ellipsis}")
}

#[cfg(test)]
mod tests;

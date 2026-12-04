//! Pure scene and tab identity types shared by `nuo_view::view_header` and the
//! interactive surface router (`[INV-ARCH-VIEW-ZERO-IO]`).

/// Root full-screen scene identifier (closed set of destinations).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SceneKind {
    /// The live thread: transcript + composer. The workspace a thread tab shows.
    Thread,
    /// The session and cluster dashboard (`/dashboard`).
    Dashboard,
    /// The full-screen settings center (`/config` / `/settings`).
    Settings,
    /// Deep-dive inspection into a spawned subagent's execution stream.
    Subagent,
    /// One command step's whole log, opened from the transcript's fold block
    /// (`v` / `view full log`) as a peer of the transcript rather than a floating
    /// dialog over it ( `[INV-LAYER-01]`).
    CommandLog,
    /// Fullscreen diff viewer for session file changes.
    Diff,
    /// The sovereign, read-only Help reference page. The contextual
    /// `F1` card remains a `DialogKind::Help`; this scene is the complete
    /// catalog the card's `→ full help` opens.
    Help,
    /// The empty desk: the client stands here when it holds no tab at all
    ///.
    ///
    /// Not a workspace and not a tab: it has no thread, so it has no composer,
    /// no transcript, and no caret. It exists so that "the client has no view"
    /// is a state with a surface instead of an exit — and it is the client's
    /// `Default`, because a router that owns no tab owns no workspace.
    #[default]
    Home,
}

impl SceneKind {
    /// Every scene, in declaration order.
    ///
    /// The enumeration every exhaustive claim about scenes iterates, so "does
    /// this property hold for all of them?" is a loop rather than a literal list
    /// a ninth scene can be absent from.
    pub const ALL: [Self; 8] = [
        Self::Thread,
        Self::Dashboard,
        Self::Settings,
        Self::Subagent,
        Self::CommandLog,
        Self::Diff,
        Self::Help,
        Self::Home,
    ];

    /// Human label: palette section titles and context headers.
    pub fn label(self) -> &'static str {
        match self {
            Self::Thread => "Thread",
            Self::Dashboard => "Session dashboard",
            Self::Settings => "Settings",
            Self::Subagent => "Subagent",
            Self::CommandLog => "Command log",
            Self::Diff => "Diff viewer",
            Self::Help => "Help",
            Self::Home => "Empty desk",
        }
    }

    /// The scene-head label.
    pub fn scene_label(self) -> &'static str {
        match self {
            Self::Thread => "thread",
            Self::Dashboard => "dashboard",
            Self::Settings => "settings",
            Self::Subagent => "subagent",
            Self::CommandLog => "log",
            Self::Diff => "diff",
            Self::Help => "help",
            Self::Home => "home",
        }
    }

    /// The breadcrumb label shown in the tab navigation bar.
    pub fn breadcrumb_label(self) -> &'static str {
        self.scene_label()
    }

    /// Whether this scene **is** the chat workspace: a transcript with a
    /// composer attached to it.
    ///
    /// This is a *capability of the scene*, and it is the one property the
    /// shell actually asks about. Two consequences follow from it, and they are
    /// the same fact seen twice:
    ///
    /// - the chat scenes do not replace the frame's chrome, they *are* its
    ///   body — so a body renderer draws them and the shared stage paints the
    ///   head band and footer around them;
    /// - every other scene owns the whole viewport (its own body *and* its own
    ///   footer), so the transcript pass does not run, the composer keeps no
    ///   height, its hint bar is absent, and ↑/↓ page its own body instead of
    ///   walking a chat list.
    ///
    /// Call sites used to spell this out as the literal set
    /// `Dashboard | Settings | CommandLog | Diff` — seven copies of one fact,
    /// which is how a fifth scene could be added and still have the composer
    /// measured behind it. A declared capability cannot drift from itself.
    ///
    /// (This replaces a dead `is_reading_scene` whose doc claimed to decide
    /// "whether the chat pane and its composer are hidden". It did not: no
    /// caller read it, and it named a different, narrower set — `CommandLog |
    /// Diff` — than the one every call site wrote out. A predicate nobody reads
    /// is not a capability; it is a label, and it was already wrong.)
    pub fn is_chat_pane(self) -> bool {
        matches!(self, Self::Thread | Self::Subagent)
    }

    /// Whether this scene **stands on a thread**: a transcript or a reading of
    /// one, as opposed to a workspace or the empty desk.
    ///
    /// The question "may a thread-scoped surface present here?" is not the same
    /// as [`Self::is_chat_pane`] — a command log belongs to a thread without
    /// being a chat pane — and it is emphatically not "does the client hold a
    /// tab" ( `[INV-HOME-01]`). One declaration, asked once.
    pub fn has_thread_subject(self) -> bool {
        self.is_chat_pane() || self == Self::CommandLog || self == Self::Diff
    }

    /// Whether this scene is a reading of a thread, i.e. a scene a thread tab
    /// hosts (`[INV-SCENE-04]`). The one statement of that set: tab container
    /// discipline and thread-surface availability both ask it.
    pub fn belongs_to_thread(self) -> bool {
        match self {
            Self::Thread | Self::Subagent | Self::CommandLog | Self::Diff => true,
            // A workspace scene belongs to a workspace tab. `Help` is the newest member:
            // the reference is a singleton peer of Dashboard and Settings, so a
            // thread tab must never host it. `Home` is not a tab scene at all: the desk
            // that stands on no tab cannot be pushed into one.
            Self::Dashboard | Self::Settings | Self::Help | Self::Home => false,
        }
    }
}

/// Discriminator for a client tab container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TabKind {
    Thread(String),
    Dashboard,
    Settings,
    /// The singleton Help reference page.
    Help,
}

/// One client-owned tab in the viewport strip ( `[INV-TAB-01]`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientTab {
    pub kind: TabKind,
    /// Authentic semantic title of the tab, if established ( `[INV-TITLE-01, INV-TAB-08]`).
    pub title: Option<String>,
    /// Tab-autonomous navigation history stack ( `[INV-HEAD-02]`).
    pub history: Vec<SceneKind>,
    /// Pointer within `history` for Back/Forward navigation.
    pub cursor: usize,
}

impl ClientTab {
    pub fn thread(id: impl Into<String>, title: Option<impl Into<String>>) -> Self {
        let id_str = id.into();
        Self {
            kind: TabKind::Thread(id_str),
            title: title
                .map(|t| t.into())
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty()),
            history: vec![SceneKind::Thread],
            cursor: 0,
        }
    }

    pub fn dashboard() -> Self {
        Self {
            kind: TabKind::Dashboard,
            title: Some("Dashboard".to_string()),
            history: vec![SceneKind::Dashboard],
            cursor: 0,
        }
    }

    pub fn settings() -> Self {
        Self {
            kind: TabKind::Settings,
            title: Some("Settings".to_string()),
            history: vec![SceneKind::Settings],
            cursor: 0,
        }
    }

    /// The sovereign Help reference tab.
    pub fn help() -> Self {
        Self {
            kind: TabKind::Help,
            title: Some("Help".to_string()),
            history: vec![SceneKind::Help],
            cursor: 0,
        }
    }

    pub fn label(&self) -> &str {
        match &self.kind {
            TabKind::Thread(_) => self.title.as_deref().unwrap_or("thread"),
            TabKind::Dashboard => "Dashboard",
            TabKind::Settings => "Settings",
            TabKind::Help => "Help",
        }
    }

    /// Return the authentic semantic display title, or None if untitled ( `[INV-TITLE-01, INV-TAB-08]`).
    pub fn display_title(&self) -> Option<&str> {
        match &self.kind {
            TabKind::Thread(_) => self.title.as_deref(),
            TabKind::Dashboard => Some("dashboard"),
            TabKind::Settings => Some("settings"),
            TabKind::Help => Some("help"),
        }
    }

    pub fn is_thread(&self) -> bool {
        matches!(self.kind, TabKind::Thread(_))
    }

    pub fn thread_id(&self) -> Option<&str> {
        match &self.kind {
            TabKind::Thread(id) => Some(id.as_str()),
            _ => None,
        }
    }

    pub fn current_scene(&self) -> SceneKind {
        self.history
            .get(self.cursor)
            .copied()
            .unwrap_or(match &self.kind {
                TabKind::Thread(_) => SceneKind::Thread,
                TabKind::Dashboard => SceneKind::Dashboard,
                TabKind::Settings => SceneKind::Settings,
                TabKind::Help => SceneKind::Help,
            })
    }

    pub fn can_back(&self) -> bool {
        self.cursor > 0
    }

    pub fn can_forward(&self) -> bool {
        self.cursor + 1 < self.history.len()
    }

    /// Whether this tab container accepts `scene` under `[INV-SCENE-04]`.
    pub fn accepts_scene(&self, scene: SceneKind) -> bool {
        match &self.kind {
            TabKind::Thread(_) => scene.belongs_to_thread(),
            TabKind::Dashboard => matches!(scene, SceneKind::Dashboard),
            TabKind::Settings => matches!(scene, SceneKind::Settings),
            TabKind::Help => matches!(scene, SceneKind::Help),
        }
    }

    /// Push a scene onto this tab's history stack if allowed by container discipline.
    /// Returns `false` when the scene was rejected as cross-container pollution.
    pub fn push_scene(&mut self, scene: SceneKind) -> bool {
        if self.current_scene() == scene {
            return true;
        }
        if !self.accepts_scene(scene) {
            return false;
        }
        self.history.truncate(self.cursor + 1);
        self.history.push(scene);
        self.cursor = self.history.len() - 1;
        true
    }

    pub fn back(&mut self) -> Option<SceneKind> {
        if self.can_back() {
            self.cursor -= 1;
            Some(self.current_scene())
        } else {
            None
        }
    }

    pub fn forward(&mut self) -> Option<SceneKind> {
        if self.can_forward() {
            self.cursor += 1;
            Some(self.current_scene())
        } else {
            None
        }
    }

    pub fn breadcrumbs(&self) -> &[SceneKind] {
        &self.history[..=self.cursor]
    }
}

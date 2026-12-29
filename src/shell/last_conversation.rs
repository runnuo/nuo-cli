//! Persistent record of the user's most recent conversation setup.
//!
//! When the user chooses "Start conversation" on a Blank Tab, Nuo launches a
//! fresh thread reusing the last conversation's mode (agent/role, multi-agent
//! room, safety posture, and whether that mode binds a workspace). If the mode
//! requires a workspace, it binds to the current CLI startup workspace
//! (`project_scope`); if the last conversation was unbound, the new thread
//! starts unbound as well.
//!
//! Stored at `$XDG_STATE_HOME/nuo-cli/last_conversation.json`. Unit tests use
//! [`LastConversationStore::in_memory`] so tests never touch user state on disk.

use std::path::{Path, PathBuf};

use nuo_protocol::{FloorMode, RoomConfig, ThreadInitOptions};
use nuo_ui_primitives::design::JOIN_ENUMERATE_COLS;

const fn default_confined() -> bool {
    true
}

const fn default_needs_workspace() -> bool {
    true
}

/// Snapshot of the last conversation's reusable mode/configuration.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LastConversationMode {
    /// Canonical agent / role id (`None` = built-in `developer`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    /// Authentic display label of the agent (e.g. `"Developer"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_name: Option<String>,
    /// Multi-agent group chat room configuration, when the last conversation
    /// was a room.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room: Option<RoomConfig>,
    /// Whether auto-approve (`--auto-approve` / `/auto-approve on`) was active.
    #[serde(default)]
    pub unattended: bool,
    /// Whether workspace filesystem confinement was active (default `true`).
    #[serde(default = "default_confined")]
    pub confined: bool,
    /// Whether this conversation mode uses a workspace directory. When `true`,
    /// launching binds to the current CLI startup workspace; when `false`, the
    /// new thread launches unbound.
    #[serde(default = "default_needs_workspace")]
    pub needs_workspace: bool,
}

impl Default for LastConversationMode {
    fn default() -> Self {
        Self {
            role: None,
            agent_name: Some("Developer".to_string()),
            room: None,
            unattended: false,
            confined: true,
            needs_workspace: true,
        }
    }
}

impl LastConversationMode {
    /// Seed a fallback mode from launch-time [`ThreadInitOptions`] when no
    /// persisted record exists yet.
    pub fn from_init_options(options: &ThreadInitOptions) -> Self {
        let role = options
            .role
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let agent_name = match role.as_deref() {
            None | Some("developer") => Some("Developer".to_string()),
            Some(other) => Some(other.to_string()),
        };
        Self {
            role,
            agent_name,
            room: None,
            unattended: options.unattended,
            confined: options.confined,
            needs_workspace: true,
        }
    }

    /// Build the [`ThreadInitOptions`] for launching a fresh thread with this
    /// mode.
    pub fn to_init_options(&self) -> ThreadInitOptions {
        let role = self
            .room
            .as_ref()
            .and_then(|room| room.members.first().map(|m| m.id.clone()))
            .or_else(|| self.role.clone());
        ThreadInitOptions::new(self.unattended, self.confined).with_role(role)
    }

    /// Resolve the workspace path for launching a thread in this mode.
    ///
    /// If the conversation mode requires a workspace, binds to the workspace
    /// where the CLI was launched (`cli_workspace`); otherwise starts unbound.
    pub fn resolve_workspace(&self, cli_workspace: Option<&Path>) -> Option<PathBuf> {
        if self.needs_workspace {
            cli_workspace.map(Path::to_path_buf)
        } else {
            None
        }
    }

    /// Build the `/room create …` slash command needed to restore a multi-agent
    /// room once the new thread reaches `Ready`.
    pub fn room_create_command(&self) -> Option<String> {
        let room = self.room.as_ref()?;
        if room.members.len() < 2 {
            return None;
        }
        let mut cmd = String::from("/room create");
        for member in &room.members {
            cmd.push(' ');
            cmd.push_str(&quote_slash_arg(&member.id));
        }
        if let Some(name) = room
            .name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            cmd.push_str(" --name ");
            cmd.push_str(&quote_slash_arg(name));
        }
        if room.mode != FloorMode::MentionOrRoundRobin {
            cmd.push_str(" --mode ");
            cmd.push_str(room.mode.as_str());
        }
        cmd.push_str(" --max-turns ");
        cmd.push_str(&room.max_turns_per_round.to_string());
        Some(cmd)
    }

    /// Concise display label for the Blank Tab's primary launch option, using
    /// the visual language's two-column peer gap (`JOIN_ENUMERATE_COLS`).
    pub fn summary_label(&self, cli_workspace: Option<&Path>) -> String {
        let mut parts: Vec<String> = Vec::with_capacity(4);
        let subject = if let Some(ref room) = self.room {
            room.header_label()
        } else if let Some(name) = self
            .agent_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            name.to_string()
        } else if let Some(role) = self
            .role
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            role.to_string()
        } else {
            "Developer".to_string()
        };
        parts.push(subject);

        if self.unattended {
            parts.push("auto".to_string());
        }
        if !self.confined {
            parts.push("open".to_string());
        }
        if self.needs_workspace {
            if let Some(ws) = cli_workspace {
                parts.push(nuo_view::chrome::tilde_home(ws));
            }
        } else {
            parts.push("unbound".to_string());
        }

        let sep = " ".repeat(JOIN_ENUMERATE_COLS);
        parts.join(&sep)
    }
}

fn quote_slash_arg(value: &str) -> String {
    if !value.is_empty()
        && value
            .chars()
            .all(|c| !c.is_whitespace() && c != '"' && c != '\'' && c != '\\')
    {
        value.to_string()
    } else {
        let escaped = value.replace('\\', "\\\\").replace('"', "\\\"");
        format!("\"{escaped}\"")
    }
}

/// Client-side store for [`LastConversationMode`].
#[derive(Debug, Clone)]
pub struct LastConversationStore {
    path: PathBuf,
    persist: bool,
    last: Option<LastConversationMode>,
}

impl LastConversationStore {
    /// An in-memory store that never touches the filesystem (for unit tests).
    #[cfg(test)]
    pub fn in_memory() -> Self {
        Self {
            path: PathBuf::new(),
            persist: false,
            last: None,
        }
    }

    /// Load from the canonical CLI state directory.
    pub fn load_default() -> Self {
        let path = nuo_host::paths::for_app(nuo_host::paths::CLI_APP_NAME)
            .state_dir
            .join("last_conversation.json");
        Self::load(path)
    }

    /// Load from `path`, tolerating a missing or unreadable file.
    pub fn load(path: PathBuf) -> Self {
        let last = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<LastConversationMode>(&bytes).ok());
        Self {
            path,
            persist: true,
            last,
        }
    }

    /// The stored mode, if one has been recorded.
    pub fn stored(&self) -> Option<&LastConversationMode> {
        self.last.as_ref()
    }

    /// The mode to launch with: stored record if present, else fallback seeded
    /// from launch options (defaulting to `Developer` in the startup workspace).
    pub fn effective(&self, fallback: &ThreadInitOptions) -> LastConversationMode {
        self.last
            .clone()
            .unwrap_or_else(|| LastConversationMode::from_init_options(fallback))
    }

    /// Record `mode` if it differs from the stored record, persisting atomically
    /// when enabled. Returns `true` if the stored record changed.
    pub fn record(&mut self, mode: LastConversationMode) -> bool {
        if self.last.as_ref() == Some(&mode) {
            return false;
        }
        self.last = Some(mode);
        if self.persist
            && let Some(ref saved) = self.last
            && let Err(error) = nuo_host::fsutil::atomic_write_json(&self.path, saved)
        {
            tracing::warn!(
                %error,
                path = %self.path.display(),
                "could not persist last conversation mode"
            );
        }
        true
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;
    use nuo_protocol::RoomMember;

    #[test]
    fn default_mode_uses_developer_and_cli_workspace() {
        let store = LastConversationStore::in_memory();
        let mode = store.effective(&ThreadInitOptions::default());
        assert_eq!(mode.role, None);
        assert!(mode.needs_workspace);
        assert!(mode.confined);
        assert!(!mode.unattended);
        assert_eq!(
            mode.resolve_workspace(Some(Path::new("/tmp/project"))),
            Some(PathBuf::from("/tmp/project"))
        );
        assert!(
            mode.summary_label(Some(Path::new("/tmp/project")))
                .contains("Developer")
        );
        assert!(
            mode.summary_label(Some(Path::new("/tmp/project")))
                .contains("/tmp/project")
        );
    }

    #[test]
    fn unbound_mode_omits_cli_workspace_on_launch() {
        let mode = LastConversationMode {
            role: Some("philosophist".to_string()),
            agent_name: Some("Philosophist".to_string()),
            room: None,
            unattended: false,
            confined: true,
            needs_workspace: false,
        };
        assert_eq!(
            mode.resolve_workspace(Some(Path::new("/tmp/project"))),
            None
        );
        let summary = mode.summary_label(Some(Path::new("/tmp/project")));
        assert!(summary.contains("Philosophist"), "{summary}");
        assert!(summary.contains("unbound"), "{summary}");
        assert!(!summary.contains("/tmp/project"), "{summary}");
    }

    #[test]
    fn room_mode_produces_valid_room_create_command_and_lead_role() {
        let mut room = RoomConfig::new(vec![
            RoomMember::new("developer", "Developer"),
            RoomMember::new("reviewer", "Reviewer"),
        ])
        .unwrap();
        room.name = Some("Design Review".to_string());
        room.mode = FloorMode::MentionOnly;
        room.max_turns_per_round = 4;

        let mode = LastConversationMode {
            role: Some("reviewer".to_string()),
            agent_name: Some("Reviewer".to_string()),
            room: Some(room),
            unattended: true,
            confined: false,
            needs_workspace: true,
        };
        let init = mode.to_init_options();
        assert_eq!(init.role.as_deref(), Some("developer"));
        assert!(init.unattended);
        assert!(!init.confined);

        let cmd = mode.room_create_command().unwrap();
        assert_eq!(
            cmd,
            "/room create developer reviewer --name \"Design Review\" --mode mention-only --max-turns 4"
        );
        let summary = mode.summary_label(Some(Path::new("/tmp/proj")));
        assert!(summary.contains("auto"), "{summary}");
        assert!(summary.contains("open"), "{summary}");
        assert!(!summary.contains('\u{00B7}'), "{summary}");
    }

    #[test]
    fn store_persists_and_reloads_atomically() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("last_conversation.json");
        let mut store = LastConversationStore::load(path.clone());
        assert!(store.stored().is_none());

        let mode = LastConversationMode {
            role: Some("ops".to_string()),
            agent_name: Some("Ops".to_string()),
            room: None,
            unattended: true,
            confined: true,
            needs_workspace: true,
        };
        assert!(store.record(mode.clone()));
        assert!(!store.record(mode.clone()), "unchanged write is a no-op");

        let reloaded = LastConversationStore::load(path);
        assert_eq!(reloaded.stored(), Some(&mode));
    }
}

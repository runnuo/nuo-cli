//! The client slash-discovery catalog.
//!
//! Projects client routes (`action_routes::ROUTES`), known server slash commands,
//! and dashboard-console verbs (`ConsoleVerb::ALL`) into one discovery list with
//! zero compile-time dependency on `nuo-server`.

use std::sync::LazyLock;

use crate::shell::action_routes::{ROUTES, Route, RouteSource};
use crate::shell::input::InputAction;
use crate::shell::keymap::{CommandId, find_command};
use crate::shell::overlays::dashboard::ConsoleVerb;
use nuo_protocol::action::ActionId;

/// Known server slash commands (documented Wire API vocabulary).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerBuiltin {
    Compact,
    Confinement,
    Context,
    Export,
    Fork,
    Models,
    Permissions,
    Agent,
    Memory,
    Search,
    Stats,
    Threads,
    Title,
    Tools,
    Trace,
    Tree,
    Undo,
    Language,
    AutoApprove,
    Provider,
    Diff,
    Jobs,
    Retry,
}

impl ServerBuiltin {
    pub const ALL: &'static [(&'static str, Self, &'static str)] = &[
        (
            "/models",
            Self::Models,
            "Switch the active model (context preserved)",
        ),
        (
            "/tools",
            Self::Tools,
            "Manage session tools (enable/disable)",
        ),
        (
            "/compact",
            Self::Compact,
            "Compact older rounds into durable context memory",
        ),
        (
            "/language",
            Self::Language,
            "Declare the language the agent answers in",
        ),
        (
            "/permissions",
            Self::Permissions,
            "Show or clear always-allowed tool rules",
        ),
        (
            "/auto-approve",
            Self::AutoApprove,
            "Toggle auto-approve mode (skip interactive permission prompts)",
        ),
        (
            "/confinement",
            Self::Confinement,
            "Toggle workspace filesystem confinement (confine file tools to workspace)",
        ),
        (
            "/provider",
            Self::Provider,
            "Manage installed Provider Plugins and WASM admission",
        ),
        (
            "/memory",
            Self::Memory,
            "Inspect or update the active agent's personal memory",
        ),
        (
            "/agent",
            Self::Agent,
            "Switch agent definition in place (identity and capability)",
        ),
        (
            "/search",
            Self::Search,
            "Semantic search over session history",
        ),
        ("/threads", Self::Threads, "Browse or resume past threads"),
        (
            "/title",
            Self::Title,
            "Name this thread, or regenerate its title from the conversation",
        ),
        (
            "/fork",
            Self::Fork,
            "Fork the active branch into a new cursor (round/turn granular)",
        ),
        (
            "/tree",
            Self::Tree,
            "Visual DAG thread tree and branch navigation",
        ),
        (
            "/diff",
            Self::Diff,
            "View what this thread changed, grouped by reversibility",
        ),
        (
            "/undo",
            Self::Undo,
            "Undo the last round's reversible file changes",
        ),
        (
            "/stats",
            Self::Stats,
            "View context token accounting and thread stats",
        ),
        (
            "/context",
            Self::Context,
            "Show the measured context plan: every block, its cost, and prefix drift",
        ),
        (
            "/trace",
            Self::Trace,
            "Inspect session execution trace and latency waterfall",
        ),
        (
            "/jobs",
            Self::Jobs,
            "Inspect and manage background processes and sub-subagents",
        ),
        (
            "/export",
            Self::Export,
            "Export thread to clipboard as Markdown",
        ),
        ("/retry", Self::Retry, "Retry last failed model request"),
    ];

    /// The server's accepted compatibility spellings. Kept identical to the
    /// server's own alias table: an alias the dispatcher does not resolve must
    /// never be advertised here.
    pub const ALIASES: &'static [(&'static str, Self)] = &[
        ("/role", Self::Agent),
        ("/unattended", Self::AutoApprove),
        ("/auto", Self::AutoApprove),
        ("/delegate", Self::AutoApprove),
        ("/autopilot", Self::AutoApprove),
        ("/yolo", Self::AutoApprove),
        ("/unconfine", Self::Confinement),
        ("/unconfined", Self::Confinement),
        ("/jail", Self::Confinement),
        ("/escape", Self::Confinement),
    ];

    pub fn from_slash(spelling: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .find(|(s, _, _)| *s == spelling)
            .map(|(_, cmd, _)| *cmd)
            .or_else(|| {
                Self::ALIASES
                    .iter()
                    .find(|(s, _)| *s == spelling)
                    .map(|(_, cmd)| *cmd)
            })
    }

    pub fn summary(self) -> &'static str {
        Self::ALL
            .iter()
            .find(|(_, cmd, _)| *cmd == self)
            .map(|(_, _, summary)| *summary)
            .unwrap_or("server command")
    }
}

/// Who gives a spelling its meaning.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlashOwner {
    /// A composition declared by the action manifest.
    Manifest(ActionId),
    /// A server built-in, canonical or alias target.
    Builtin(ServerBuiltin),
    /// A client-owned workspace route with no server meaning.
    Client(CommandId),
    /// A dashboard-console verb; never a composer spelling.
    Console(ConsoleVerb),
}

/// Where a spelling is accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SlashReach {
    /// `action_routes::ROUTES` intercepts it before the wire.
    ComposerRoute,
    /// The server's built-in dispatcher answers it.
    ServerBuiltin,
    /// The dashboard console parser answers it.
    DashboardConsole,
}

/// One discoverable slash spelling.
#[derive(Debug, Clone)]
pub struct SlashEntry {
    pub spelling: &'static str,
    /// Exactly one canonical spelling per owner; aliases are `false`.
    pub canonical: bool,
    pub owner: SlashOwner,
    pub reach: Vec<SlashReach>,
    pub summary: &'static str,
    /// The client command this spelling belongs to, when one exists.
    pub command: Option<CommandId>,
}

impl SlashEntry {
    fn add_reach(&mut self, reach: SlashReach) {
        if !self.reach.contains(&reach) {
            self.reach.push(reach);
        }
    }
}

/// Every catalogued spelling, canonical entries first within each owner group.
pub fn all() -> &'static [SlashEntry] {
    static ALL: LazyLock<Vec<SlashEntry>> = LazyLock::new(build);
    &ALL
}

/// Canonical spellings only, in declaration order.
pub fn canonical_spellings() -> Vec<&'static str> {
    all()
        .iter()
        .filter(|entry| entry.canonical)
        .map(|entry| entry.spelling)
        .collect()
}

/// Every spelling that belongs to `command`, canonical first.
pub fn spellings_for(command: CommandId) -> Vec<&'static str> {
    let mut entries: Vec<&SlashEntry> = all()
        .iter()
        .filter(|entry| entry.command == Some(command))
        .collect();
    entries.sort_by_key(|entry| !entry.canonical);
    entries.into_iter().map(|entry| entry.spelling).collect()
}

/// The spelling a surface prints beside a command, when one exists.
pub fn primary_for(command: CommandId) -> Option<&'static str> {
    spellings_for(command).into_iter().next()
}

fn build() -> Vec<SlashEntry> {
    let mut entries: Vec<SlashEntry> = Vec::new();

    for route in ROUTES {
        let command = route_command(route);
        for (index, spelling) in route.spellings.iter().copied().enumerate() {
            let canonical = index == 0;
            let (owner, reach, summary) = match route.source {
                RouteSource::Manifest(id) => (
                    SlashOwner::Manifest(id),
                    SlashReach::ComposerRoute,
                    summary_for(spelling, command),
                ),
                RouteSource::Retired { .. } => continue,
                RouteSource::ClientOnly { .. } => match ServerBuiltin::from_slash(spelling) {
                    Some(builtin) => (
                        SlashOwner::Builtin(builtin),
                        SlashReach::ServerBuiltin,
                        builtin.summary(),
                    ),
                    None => {
                        let Some(command) = command else {
                            continue;
                        };
                        (
                            SlashOwner::Client(command),
                            SlashReach::ComposerRoute,
                            summary_for(spelling, Some(command)),
                        )
                    }
                },
            };
            let mut reach = vec![reach];
            if matches!(owner, SlashOwner::Builtin(_)) {
                reach.push(SlashReach::ComposerRoute);
            }
            merge(
                &mut entries,
                SlashEntry {
                    spelling,
                    canonical,
                    owner,
                    reach,
                    summary,
                    command,
                },
            );
        }
    }

    for (spelling, cmd, summary) in ServerBuiltin::ALL {
        merge(
            &mut entries,
            SlashEntry {
                spelling,
                canonical: true,
                owner: SlashOwner::Builtin(*cmd),
                reach: vec![SlashReach::ServerBuiltin],
                summary,
                command: command_for_builtin(*cmd),
            },
        );
    }

    for (spelling, target) in ServerBuiltin::ALIASES {
        merge(
            &mut entries,
            SlashEntry {
                spelling,
                canonical: false,
                owner: SlashOwner::Builtin(*target),
                reach: vec![SlashReach::ServerBuiltin],
                summary: target.summary(),
                command: command_for_builtin(*target),
            },
        );
    }

    for verb in ConsoleVerb::ALL {
        merge(
            &mut entries,
            SlashEntry {
                spelling: verb.spelling(),
                canonical: true,
                owner: SlashOwner::Console(verb),
                reach: vec![SlashReach::DashboardConsole],
                summary: verb.help_line(),
                command: None,
            },
        );
    }

    entries.sort_by_key(|entry| !entry.canonical);
    entries
}

fn merge(entries: &mut Vec<SlashEntry>, incoming: SlashEntry) {
    let Some(existing) = entries
        .iter_mut()
        .find(|entry| entry.spelling == incoming.spelling)
    else {
        entries.push(incoming);
        return;
    };
    for reach in incoming.reach {
        existing.add_reach(reach);
    }
    existing.canonical |= incoming.canonical;
    existing.owner = match (existing.owner, incoming.owner) {
        (SlashOwner::Manifest(id), _) => SlashOwner::Manifest(id),
        (_, SlashOwner::Manifest(id)) => SlashOwner::Manifest(id),
        (SlashOwner::Builtin(cmd), _) => SlashOwner::Builtin(cmd),
        (_, SlashOwner::Builtin(cmd)) => SlashOwner::Builtin(cmd),
        (owner, _) => owner,
    };
    if incoming.command.is_some() {
        existing.command = incoming.command;
    }
}

fn summary_for(spelling: &str, command: Option<CommandId>) -> &'static str {
    if let Some(builtin) = ServerBuiltin::from_slash(spelling) {
        return builtin.summary();
    }
    if let Some(command) = command
        && let Some(spec) = find_command(command)
    {
        return spec.description;
    }
    "client workspace route"
}

fn route_command(route: &Route) -> Option<CommandId> {
    let crate::shell::action_routes::RouteTarget::Fixed(target) = route.target else {
        return None;
    };
    command_for_action(target(String::new()))
}

fn command_for_action(action: InputAction) -> Option<CommandId> {
    Some(match action {
        InputAction::PaletteToggle => CommandId::CommandPalette,
        InputAction::NavigateDashboard => CommandId::NavigateDashboard,
        InputAction::NavigateSettings => CommandId::NavigateSettings,
        InputAction::CreateNewSession => CommandId::NewThread,
        InputAction::CloseTab => CommandId::CloseTab,
        InputAction::OpenSessions => CommandId::OpenSessions,
        InputAction::OpenModels => CommandId::OpenModels,
        InputAction::OpenConnections => CommandId::OpenConnections,
        InputAction::OpenPermissions => CommandId::OpenPermissions,
        InputAction::OpenTools => CommandId::OpenTools,
        InputAction::OpenUsage => CommandId::OpenUsage,
        InputAction::OpenQuotas => CommandId::OpenQuotas,
        InputAction::OpenThreadStats => CommandId::OpenThreadStats,
        InputAction::OpenSessionTrace => CommandId::OpenSessionTrace,
        InputAction::OpenContextPlan => CommandId::OpenContextPlan,
        InputAction::OpenMcp => CommandId::OpenMcp,
        InputAction::OpenSkills => CommandId::OpenSkills,
        InputAction::OpenNotices => CommandId::OpenNotices,
        InputAction::OpenPortPalette => CommandId::OpenPortShare,
        InputAction::OpenHelp => CommandId::OpenHelp,
        InputAction::OpenQueue => CommandId::OpenQueue,
        InputAction::OpenHistory => CommandId::HistorySearch,
        InputAction::ToggleFocusPlane => CommandId::ToggleFocusPlane,
        InputAction::QueueToggleBlock => CommandId::ToggleQueueBlock,
        InputAction::QueueClear => CommandId::ClearQueue,
        InputAction::RedrawScreen => CommandId::RedrawScreen,
        InputAction::PermissionsClearAll => CommandId::PermissionsClearAll,
        _ => return None,
    })
}

fn command_for_builtin(cmd: ServerBuiltin) -> Option<CommandId> {
    Some(match cmd {
        ServerBuiltin::Models => CommandId::OpenModels,
        ServerBuiltin::Tools => CommandId::OpenTools,
        ServerBuiltin::Permissions => CommandId::OpenPermissions,
        ServerBuiltin::Stats => CommandId::OpenThreadStats,
        ServerBuiltin::Trace => CommandId::OpenSessionTrace,
        ServerBuiltin::Context => CommandId::OpenContextPlan,
        ServerBuiltin::Threads => CommandId::OpenSessions,
        ServerBuiltin::Fork => CommandId::ForkThread,
        ServerBuiltin::Tree => CommandId::OpenTree,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_spelling_has_one_entry_and_a_reach() {
        let mut seen = std::collections::BTreeSet::new();
        for entry in all() {
            assert!(
                seen.insert(entry.spelling),
                "spelling {} appears twice",
                entry.spelling
            );
            assert!(
                !entry.reach.is_empty(),
                "{} is advertised with no dispatcher",
                entry.spelling
            );
            assert!(
                !entry.summary.is_empty(),
                "{} has no summary",
                entry.spelling
            );
        }
    }

    #[test]
    fn every_live_client_route_is_catalogued() {
        for route in ROUTES {
            if matches!(route.source, RouteSource::Retired { .. }) {
                continue;
            }
            for spelling in route.spellings {
                assert!(
                    all().iter().any(|entry| entry.spelling == *spelling),
                    "route {spelling} missing from the catalog"
                );
            }
        }
    }

    #[test]
    fn retired_spellings_are_never_advertised() {
        for route in ROUTES {
            let RouteSource::Retired { .. } = route.source else {
                continue;
            };
            for spelling in route.spellings {
                assert!(
                    !all().iter().any(|entry| entry.spelling == *spelling),
                    "{spelling} is retired and must not be advertised"
                );
            }
        }
    }

    #[test]
    fn every_builtin_and_alias_is_catalogued() {
        for (spelling, _, _) in ServerBuiltin::ALL {
            let entry = all()
                .iter()
                .find(|entry| entry.spelling == *spelling)
                .unwrap_or_else(|| panic!("builtin {spelling} missing"));
            assert!(entry.canonical, "builtin {spelling} must be canonical");
            assert!(entry.reach.contains(&SlashReach::ServerBuiltin));
        }
        for (spelling, _) in ServerBuiltin::ALIASES {
            let entry = all()
                .iter()
                .find(|entry| entry.spelling == *spelling)
                .unwrap_or_else(|| panic!("alias {spelling} missing"));
            assert!(!entry.canonical, "alias {spelling} must not be canonical");
        }
    }

    #[test]
    fn command_lookup_returns_canonical_first() {
        assert!(spellings_for(CommandId::NewThread).is_empty());
        assert_eq!(primary_for(CommandId::OpenSessions), Some("/threads"));
        assert_eq!(
            primary_for(CommandId::OpenPermissions),
            Some("/permissions")
        );
    }

    #[test]
    fn console_verbs_never_claim_a_composer_route() {
        for entry in all()
            .iter()
            .filter(|entry| matches!(entry.owner, SlashOwner::Console(_)))
        {
            assert_eq!(entry.reach, vec![SlashReach::DashboardConsole]);
        }
    }
}

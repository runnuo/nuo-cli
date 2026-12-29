//! The `nuo` command line — modern, pure, uncompromising CLI topology.
//!
//! Read-only connection probes live under `nuo status`. Host administration belongs to `nuo-server`.
//! - **Zero scene leakage**: Internal TUI scenes (`dashboard`, `settings`,
//!   `attach`) belong strictly inside the interactive experience, never exposed
//!   as redundant top-level CLI commands.
//! - **Single clean entrypoints**:
//!   - Bare `nuo`: launches the interactive semantic terminal.
//!   - `nuo --headless -p <prompt>`: executes headless turns.
//!   - `nuo status`: high-level application health and session dashboard.
//! - **The parser is a table, not a hand-rolled ladder.** One spec drives
//!   parsing, help, error messages, and shell completions.
//!
//! This module decides *what was asked*; the dispatch in `main.rs` decides
//! *what happens*.

use std::collections::BTreeMap;
use std::path::PathBuf;

// The parsed command line

/// What the user asked the binary to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Mode {
    /// Interactive UI session, thread picker, or headless run (`nuo` unified engine).
    /// Carries the raw interactive arguments; the host binary parses them with
    /// the presentation crate, which is linked only under the `interactive`
    /// feature (`[INV-ARCH-CLI-LEAN-LINK]`).
    Interactive(Vec<String>),
    /// `nuo thread …`.
    Thread(ThreadAction),
    /// Read-only server diagnostics (`nuo status`).
    Status(StatusAction),
    /// `nuo update …` — the self-updating client.
    Update(UpdateAction),
    Extension(Vec<String>),
    Package(crate::commands::package::Command, bool),
    Action(Vec<String>, bool),
    Data(Vec<String>),
    Voice(nuo::transport::voice::Options),
    Computer(nuo::transport::computer::Options),
    /// `nuo init [dir]` — scaffold project instructions and `.nuo/skills/`.
    ///
    /// A workspace mutation, so it lives here rather than in the composer's slash
    /// vocabulary: the composer serves the thread, its session and its project's runtime
    /// posture, and creating on-disk config is none of those.
    Init {
        dir: Option<String>,
    },
    /// `nuo completions <shell>`.
    Completions(Shell),
    /// `--version` / `-V`.
    Version,
    /// `--help` / `-h` / `help [topic]`.
    Help(Option<String>),
}

/// `nuo thread …`
#[derive(Debug, Clone, PartialEq)]
pub enum ThreadAction {
    /// `nuo thread` or `nuo thread open [id]` — launch interactive TUI into the
    /// thread picker or a specific thread, with an optional initial role.
    Open {
        id: Option<String>,
        role: Option<String>,
    },
    /// `nuo thread ls` — list durable + hosted thread history with orthogonal
    /// `--role` and `--workspace` filters.
    List {
        json: bool,
        hosted: bool,
        role: Option<String>,
        workspace: Option<PathBuf>,
    },
    /// `nuo thread stop <id>` / `nuo thread stop --all` — runtime-only
    /// termination; durable history survives.
    Stop {
        id: Option<String>,
        all: bool,
        force: bool,
        role: Option<String>,
        workspace: Option<PathBuf>,
    },
    /// `nuo thread rm <id>` / `nuo thread rm --all` — permanently delete
    /// durable thread history matching the optional filters.
    Delete {
        id: Option<String>,
        all: bool,
        force: bool,
        dry_run: bool,
        role: Option<String>,
        workspace: Option<PathBuf>,
    },
}

/// `nuo update` actions.
///
/// Three phases are named once, in [`nuo::update`]: `Staged` (downloaded and
/// verified), `Installed` (atomically replaced on disk), `Activated` (the new
/// image is running). The action type itself lives in the update domain; this
/// module re-exports it so the CLI table and the command share one definition.
pub use nuo::update::UpdateAction;

/// All probes use a session-free Wire handshake.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Probe {
    Ping,
    Info,
    Check,
}

#[derive(Debug, Clone, PartialEq)]
pub enum StatusAction {
    Probe {
        kind: Probe,
        json: bool,
        remote: Option<nuo::transport::RemoteServer>,
    },
    /// `nuo status` — the server's session table and endpoints.
    Status {
        remote: Option<nuo::transport::RemoteServer>,
        watch: bool,
        json: bool,
        include_idle: bool,
        diagnostic: bool,
    },
}

/// A shell whose completion script `nuo completions` can print.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shell {
    Bash,
    Zsh,
    Fish,
}

impl Shell {
    fn from_name(name: &str) -> Option<Self> {
        match name {
            "bash" => Some(Self::Bash),
            "zsh" => Some(Self::Zsh),
            "fish" => Some(Self::Fish),
            _ => None,
        }
    }
}

/// The parsed command line: the [`Mode`] plus the global options.
#[derive(Debug, Clone)]
pub struct CliArgs {
    pub mode: Mode,
    /// `--project <path>`: operate on the project at `<path>`.
    pub project: Option<PathBuf>,
}

// The command spec — one source of truth for parse, help, and completion

/// A command or subcommand entry.
struct Spec {
    /// The canonical name (what help and completion advertise).
    name: &'static str,
    /// Accepted spellings — canonical first, aliases after. Aliases parse
    /// but are not advertised: they exist to retire gently.
    names: &'static [&'static str],
    about: &'static str,
}

const THREAD_SUBS: &[Spec] = &[
    Spec {
        name: "open",
        names: &["open", "attach", "resume"],
        about: "open interactive thread picker or attach to thread by id",
    },
    Spec {
        name: "ls",
        names: &["ls", "list"],
        about: "list thread history (filterable by --agent and --workspace)",
    },
    Spec {
        name: "stop",
        names: &["stop", "kill"],
        about: "stop hosted threads without deleting their history",
    },
    Spec {
        name: "rm",
        names: &["rm", "delete"],
        about: "permanently delete thread history (rm <id> or rm --all)",
    },
];

#[derive(Debug, Default)]
struct ThreadBulkArgs {
    id: Option<String>,
    all: bool,
    force: bool,
    dry_run: bool,
    role: Option<String>,
    workspace: Option<PathBuf>,
}

/// Parse the shared `stop`/`rm` grammar with orthogonal `--role` and
/// `--workspace` filters.
fn parse_thread_bulk_args(action: &str, args: &[String]) -> Result<ThreadBulkArgs, String> {
    let mut parsed = ThreadBulkArgs::default();
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        match arg.as_str() {
            "--all" | "-a" => parsed.all = true,
            "--force" | "-f" => parsed.force = true,
            "--dry-run" => parsed.dry_run = true,
            "--agent" | "--role" | "-r" => {
                i += 1;
                let Some(value) = args.get(i) else {
                    return Err(format!("thread {action}: --agent needs an agent id"));
                };
                parsed.role = Some(value.clone());
            }
            "--workspace" | "-w" => {
                i += 1;
                let Some(value) = args.get(i) else {
                    return Err(format!("thread {action}: --workspace needs a path"));
                };
                parsed.workspace = Some(PathBuf::from(value));
            }
            s if s.starts_with("--agent=") || s.starts_with("--role=") => {
                parsed.role = Some(s.split_once('=').map_or("", |(_, id)| id).to_string());
            }
            s if s.starts_with("--workspace=") => {
                parsed.workspace = Some(PathBuf::from(&s["--workspace=".len()..]));
            }
            s if s.starts_with('-') => return Err(format!("unexpected argument '{s}'")),
            s => {
                if let Some(existing) = &parsed.id {
                    return Err(format!(
                        "thread {action} accepts a single thread id, got both '{existing}' and '{s}'"
                    ));
                }
                parsed.id = Some(s.to_string());
            }
        }
        i += 1;
    }
    if parsed.id.is_some() && parsed.all {
        return Err(format!(
            "thread {action}: --all and a thread id are mutually exclusive"
        ));
    }
    if parsed.force && !parsed.all {
        return Err(format!("thread {action}: --force is only valid with --all"));
    }
    if parsed.dry_run && !parsed.all {
        return Err(format!(
            "thread {action}: --dry-run is only valid with --all"
        ));
    }
    if parsed.workspace.is_some() && !parsed.all {
        return Err(format!(
            "thread {action}: --workspace is only valid with --all"
        ));
    }
    if parsed.id.is_none() && !parsed.all {
        return Err(format!("thread {action} requires a thread id or --all"));
    }
    Ok(parsed)
}

const COMMANDS: &[Spec] = &[
    Spec {
        name: "thread",
        names: &["thread", "threads"],
        about: "browse, resume, stop, or delete thread history",
    },
    Spec {
        name: "status",
        names: &["status"],
        about: "show server health, hosted threads, and diagnostics",
    },
    Spec {
        name: "action",
        names: &["action"],
        about: "list or invoke actions on configured server plugins",
    },
    Spec {
        name: "data",
        names: &["data"],
        about: "manage knowledge, memory, artifacts and media jobs over owner IPC",
    },
    Spec {
        name: "voice",
        names: &["voice"],
        about: "stream raw mono PCM to a voice provider over owner IPC",
    },
    Spec {
        name: "computer",
        names: &["computer"],
        about: "review provider actions on an isolated character form",
    },
    Spec {
        name: "package",
        names: &["package"],
        about: "browse signed packages and review local skill or bundle installations",
    },
    Spec {
        name: "extension",
        names: &["extension"],
        about: "manage local CLI display extensions",
    },
    Spec {
        name: "update",
        names: &["update", "upgrade"],
        about: "check for and install a newer nuo release (--check to probe only)",
    },
    Spec {
        name: "init",
        names: &["init"],
        about: "scaffold project instructions and .nuo/skills/",
    },
    Spec {
        name: "completions",
        names: &["completions"],
        about: "print a shell completion script",
    },
    Spec {
        name: "help",
        names: &["help"],
        about: "print help for a command",
    },
];

/// All accepted top-level spellings → canonical command, for help topics
/// and "did you mean" suggestions.
fn command_index() -> BTreeMap<&'static str, &'static str> {
    let mut index = BTreeMap::new();
    for spec in COMMANDS {
        for name in spec.names {
            index.insert(*name, spec.name);
        }
    }
    index
}

/// Resolve a word against a spec list by canonical name or alias.
fn resolve<'a>(word: &str, specs: &'a [Spec]) -> Option<&'a Spec> {
    specs.iter().find(|s| s.names.contains(&word))
}

// Flag parsing

/// A flag misuse, rendered as `--flag: message`.
struct FlagError(String);

impl From<FlagError> for String {
    fn from(error: FlagError) -> Self {
        error.0
    }
}

impl FlagError {
    fn new(flag: &str, message: impl std::fmt::Display) -> Self {
        Self(format!("{flag}: {message}"))
    }
}

/// Split `--flag=value` into `("--flag", Some("value"))`; a bare flag is
/// `("--flag", None)`; a positional word passes through unchanged.
fn split_flag(arg: &str) -> (&str, Option<&str>) {
    match arg.split_once('=') {
        Some((name, value)) if name.starts_with("--") => (name, Some(value)),
        _ => (arg, None),
    }
}

/// `--flag value` / `--flag=value`: take the inline value or pull the
/// next token.
fn flag_value<'a, I: Iterator<Item = &'a String>>(
    flag: &str,
    inline: Option<&str>,
    iter: &mut I,
) -> Result<String, FlagError> {
    if let Some(v) = inline {
        return Ok(v.to_string());
    }
    iter.next()
        .cloned()
        .ok_or_else(|| FlagError::new(flag, "requires a value"))
}

/// The `--watch/--json/--all` flags shared by the table-shaped commands.
#[derive(Default)]
struct TableFlags {
    watch: bool,
    json: bool,
    include_idle: bool,
    diagnostic: bool,
}

fn parse_table_flags(args: &[String], diagnostic: bool) -> Result<TableFlags, FlagError> {
    let mut flags = TableFlags {
        diagnostic,
        ..TableFlags::default()
    };
    for arg in args {
        let (name, inline) = split_flag(arg);
        if inline.is_some() {
            return Err(FlagError::new(name, "does not take a value"));
        }
        match name {
            "--watch" => flags.watch = true,
            "--json" => flags.json = true,
            "--all" => flags.include_idle = true,
            "--diagnostic" | "--diag" => flags.diagnostic = true,
            other => return Err(FlagError::new(other, "not a recognized flag here")),
        }
    }
    Ok(flags)
}

fn parse_computer(args: &[String]) -> Result<Mode, String> {
    let Some((provider, flags)) = args.split_first() else {
        return Err("computer requires a provider".into());
    };
    let mut consent = false;
    let mut surface = None;
    let mut observe = Vec::new();
    let mut operate = Vec::new();
    let mut iter = flags.iter();
    while let Some(arg) = iter.next() {
        let (name, inline) = split_flag(arg);
        if name == "--consent" && inline.is_none() && !consent {
            consent = true;
            continue;
        }
        if !matches!(name, "--surface" | "--observe" | "--operate") {
            return Err("unknown or repeated computer option".into());
        }
        let value = flag_value(name, inline, &mut iter)?;
        if value.is_empty() || value.starts_with('-') {
            return Err(format!("computer requires a value for {name}"));
        }
        match name {
            "--surface" if surface.is_none() => surface = Some(PathBuf::from(value)),
            "--observe" => observe.push(value),
            "--operate" => operate.push(value),
            _ => return Err("computer requires a single surface".into()),
        }
    }
    let options = nuo::transport::computer::Options {
        provider: provider.clone(),
        consent,
        surface: surface.ok_or("computer requires --surface FILE")?,
        observe,
        operate,
    };
    options.validate()?;
    Ok(Mode::Computer(options))
}

fn parse_voice(args: &[String]) -> Result<Mode, String> {
    use nuo_protocol::voice::Format;

    let Some((provider, flags)) = args.split_first() else {
        return Err("voice requires a provider".into());
    };
    let mut consent = false;
    let mut rate = None;
    let mut input = None;
    let mut output = None;
    let mut interrupt_after = None;
    let mut iter = flags.iter();
    while let Some(arg) = iter.next() {
        let (name, inline) = split_flag(arg);
        let target = match name {
            "--consent" if inline.is_none() && !consent => {
                consent = true;
                continue;
            }
            "--rate" => &mut rate,
            "--input" => &mut input,
            "--output" => &mut output,
            "--interrupt-after" => &mut interrupt_after,
            _ => return Err(format!("unexpected voice option '{name}'")),
        };
        let value = flag_value(name, inline, &mut iter)?;
        if value.is_empty()
            || (value.starts_with('-') && value != "-")
            || target.replace(value).is_some()
        {
            return Err(format!("voice requires one value for {name}"));
        }
    }
    let options = nuo::transport::voice::Options {
        provider: provider.clone(),
        consent,
        format: match rate.as_deref().unwrap_or("16000") {
            "16000" => Format::Pcm16Khz,
            "24000" => Format::Pcm24Khz,
            _ => return Err("voice --rate must be 16000 or 24000".into()),
        },
        input: input.unwrap_or_else(|| "-".into()).into(),
        output: output.unwrap_or_else(|| "-".into()).into(),
        interrupt_after: interrupt_after
            .map(|value| {
                value
                    .parse()
                    .map_err(|_| "voice --interrupt-after needs a positive frame count")
            })
            .transpose()?,
    };
    options.validate()?;
    Ok(Mode::Voice(options))
}

fn parse_status(args: &[String], mut json: bool) -> Result<Mode, String> {
    let mut probe = None;
    let mut addr = None;
    let mut token = None;
    let mut flags = Vec::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let (name, inline) = split_flag(arg);
        match name {
            "--json" | "-j" => json = true,
            "--remote" | "--token" => {
                let value = flag_value(name, inline, &mut iter).map_err(|e| e.0)?;
                let to = if name == "--remote" {
                    &mut addr
                } else {
                    &mut token
                };
                if value.trim().is_empty() || value.starts_with('-') || to.replace(value).is_some()
                {
                    return Err(format!("expected one value for {name}"));
                }
            }
            "--ping" | "--info" | "--check" if inline.is_none() => {
                if probe.is_some() {
                    return Err("choose only one of --ping, --info or --check".into());
                }
                probe = Some(match name {
                    "--ping" => Probe::Ping,
                    "--info" => Probe::Info,
                    _ => Probe::Check,
                });
            }
            _ => flags.push(arg.clone()),
        }
    }
    let remote = match addr {
        Some(addr) => Some(nuo::transport::parse_remote(&addr, token)?),
        None if token.is_some() => return Err("--token requires --remote".into()),
        None => None,
    };
    if let Some(kind) = probe {
        if !flags.is_empty() {
            return Err("status probes accept only --remote, --token and --json".into());
        }
        return Ok(Mode::Status(StatusAction::Probe { kind, remote, json }));
    }
    let flags = parse_table_flags(&flags, false).map_err(|e| e.0)?;
    if flags.diagnostic && remote.is_some() {
        return Err("--diagnostic inspects local files only".into());
    }
    Ok(Mode::Status(StatusAction::Status {
        remote,
        watch: flags.watch,
        json: flags.json || json,
        include_idle: flags.include_idle,
        diagnostic: flags.diagnostic,
    }))
}

// parse

/// Parse the command line into [`CliArgs`]. Errors are short, actionable
/// strings; the caller owns the exit policy (GNU: stderr + exit 2).
/// Removed verbs that still deserve a targeted "use X instead" message.
/// Returns `None` for a live command.
fn removed_command_error(cmd: &str) -> Option<String> {
    Some(match cmd {
        "server" => "use 'nuo status' for diagnostics; server lifecycle belongs to your service supervisor".into(),
        "plugin" => "use 'nuo-server plugin --help' for server plugins. Install CLI plugins in the nuo-cli configuration directory under plugins/".into(),
        "service" => "server lifecycle belongs to your service supervisor (for example systemctl --user ...)".into(),
        "run" => "'run' was removed in favor of '--headless'.\n\n tip: use 'nuo --headless <prompt>' or 'nuo -p <prompt>'".into(),
        "config" => "'config' CLI commands were removed.\n\n tip: configuration is declarative in config.toml or managed interactively via /settings in TUI. Run 'nuo status' for environment overview.".into(),
        "mcp" => "'mcp' CLI commands were removed.\n\n tip: MCP servers are configured declaratively in config.toml or managed via /mcp in TUI. Run 'nuo status' to check MCP health.".into(),
        "skill" | "skills" => "'skill' CLI commands were removed.\n\n tip: skills are discovered from .nuo/skills/ or managed via /skills in TUI. Run 'nuo status' for overview.".into(),
        "resume" => "'resume' was unified into 'nuo -t' / 'nuo thread'.\n\n tip: use 'nuo -t' to select a thread interactively, or 'nuo -t <id>' to resume by id.".into(),
        "session" | "sessions" => "'session' was removed in favor of 'nuo thread'.\n\n tip: use 'nuo thread' to browse threads, or 'nuo thread ls'.".into(),
        _ => return None,
    })
}

pub fn parse(args: &[String]) -> Result<CliArgs, String> {
    let mut project: Option<PathBuf> = None;
    let mut json = false;
    let mut version = false;
    let mut rest: Vec<String> = Vec::new();

    let mut iter = args.iter().peekable();
    while let Some(arg) = iter.next() {
        let (name, inline) = split_flag(arg);
        match name {
            "--project" => {
                project = Some(PathBuf::from(flag_value("--project", inline, &mut iter)?));
            }
            "--home" => {
                return Err(
                    "--home was removed: set the NUO_HOME environment variable instead (e.g. NUO_HOME=/tmp/dev)"
                        .into(),
                );
            }
            "--config-dir" | "--data-dir" | "--state-dir" | "--cache-dir" => {
                return Err(format!(
                    "{name} was removed: use matching NUO_*_DIR environment variables instead"
                ));
            }
            "--json" | "-j" => json = true,
            "--version" | "-V" => version = true,
            "--single-instance" => {
                return Err(
                    "--single-instance was removed: the unified server owns every \
                     session, so a per-project instance lock no longer applies"
                        .into(),
                );
            }
            _ => rest.push(arg.clone()),
        }
    }

    let base = |mode| CliArgs {
        mode,
        project: project.clone(),
    };
    let ok = |mode| Ok(base(mode));
    let parse_interactive = |input_args: &[String]| -> Result<CliArgs, String> {
        // Eagerly validate the interactive grammar when the presentation crate
        // is linked; the lean build defers to a runtime "unavailable" error.
        #[cfg(feature = "interactive")]
        nuo::shell::cli::parse(input_args)?;
        Ok(base(Mode::Interactive(input_args.to_vec())))
    };

    if version {
        return ok(Mode::Version);
    }

    // Help is position-sensitive: bare `--help`/`-h`/`help` is top-level;
    // `help <topic>` and `<command> --help` are the topic form.
    if let Some(first) = rest.first().map(String::as_str) {
        if first == "-h" || first == "--help" || (first == "help" && rest.len() == 1) {
            return ok(Mode::Help(None));
        }
        if first == "help" {
            let topic = &rest[1];
            return if command_index().contains_key(topic.as_str()) {
                ok(Mode::Help(Some(topic.clone())))
            } else {
                Err(format!("unknown help topic '{topic}'"))
            };
        }
        if command_index().contains_key(first)
            && rest[1..].iter().any(|a| a == "-h" || a == "--help")
        {
            return ok(Mode::Help(Some(first.to_string())));
        }
    }

    let Some(cmd) = rest.first().cloned() else {
        return parse_interactive(args);
    };

    if let Some(message) = removed_command_error(&cmd) {
        return Err(message);
    }

    if cmd == "-i"
        || cmd == "--interactive"
        || cmd == "-p"
        || cmd.starts_with("-p=")
        || cmd.starts_with('-')
    {
        return parse_interactive(args);
    }

    let extra: Vec<String> = rest[1..].to_vec();
    let unexpected = |arg: &str| Err(format!("unexpected argument '{arg}' found for 'nuo {cmd}'"));

    if resolve(&cmd, COMMANDS).is_none() && !cmd.starts_with('-') {
        let tip = suggest_command(&cmd);
        if let Some(s) = tip {
            return Err(format!(
                "unrecognized command '{cmd}'\n\n  tip: a similar command exists: '{s}'"
            ));
        } else {
            // Unrecognized word without command suggestion: treat as interactive session prompt
            return parse_interactive(args);
        }
    }

    // Reachable only when `cmd` matched a spec above (the match arm's
    // fallback errors out otherwise), so the resolve is infallible here.
    let Some(spec) = resolve(&cmd, COMMANDS) else {
        return Err(format!("unrecognized command '{cmd}'"));
    };
    let mode = match spec.name {
        "status" => parse_status(&extra, json)?,
        "thread" => {
            let (sub, sub_extra) = if extra.is_empty() {
                (
                    &Spec {
                        name: "open",
                        names: &["open", "attach", "resume"],
                        about: "open interactive thread picker or attach to thread by id",
                    },
                    &[][..],
                )
            } else if let Some(sub) = resolve(&extra[0], THREAD_SUBS) {
                (sub, &extra[1..])
            } else if extra[0].starts_with('-') {
                (
                    &Spec {
                        name: "ls",
                        names: &["ls", "list"],
                        about: "list thread history (filterable by --agent and --workspace)",
                    },
                    &extra[..],
                )
            } else {
                (
                    &Spec {
                        name: "open",
                        names: &["open", "attach", "resume"],
                        about: "open interactive thread picker or attach to thread by id",
                    },
                    &extra[..],
                )
            };
            match sub.name {
                "open" => {
                    let mut id = None;
                    let mut role = None;
                    let mut i = 0;
                    while i < sub_extra.len() {
                        let arg = &sub_extra[i];
                        match arg.as_str() {
                            "--agent" | "--role" | "-r" => {
                                i += 1;
                                let Some(value) = sub_extra.get(i) else {
                                    return Err("thread open: --agent needs an agent id".into());
                                };
                                role = Some(value.clone());
                            }
                            s if s.starts_with("--agent=") || s.starts_with("--role=") => {
                                role = Some(s.split_once('=').map_or("", |(_, id)| id).to_string());
                            }
                            s if s.starts_with('-') => return unexpected(s),
                            s => {
                                if let Some(existing) = &id {
                                    return Err(format!(
                                        "thread open accepts a single thread id, got both '{existing}' and '{s}'"
                                    ));
                                }
                                id = Some(s.to_string());
                            }
                        }
                        i += 1;
                    }
                    Mode::Thread(ThreadAction::Open { id, role })
                }
                "ls" => {
                    let mut json_flag = json;
                    let mut hosted = false;
                    let mut role = None;
                    let mut workspace = None;
                    let mut i = 0;
                    while i < sub_extra.len() {
                        let arg = &sub_extra[i];
                        match arg.as_str() {
                            "-j" | "--json" => json_flag = true,
                            "--hosted" => hosted = true,
                            "--agent" | "--role" | "-r" => {
                                i += 1;
                                let Some(value) = sub_extra.get(i) else {
                                    return Err("thread ls: --agent needs an agent id".into());
                                };
                                role = Some(value.clone());
                            }
                            "--workspace" | "-w" => {
                                i += 1;
                                let Some(value) = sub_extra.get(i) else {
                                    return Err("thread ls: --workspace needs a path".into());
                                };
                                workspace = Some(PathBuf::from(value));
                            }
                            bad => {
                                if let Some(value) = bad
                                    .strip_prefix("--agent=")
                                    .or_else(|| bad.strip_prefix("--role="))
                                {
                                    role = Some(value.to_string());
                                } else if let Some(value) = bad.strip_prefix("--workspace=") {
                                    workspace = Some(PathBuf::from(value));
                                } else {
                                    return unexpected(bad);
                                }
                            }
                        }
                        i += 1;
                    }
                    Mode::Thread(ThreadAction::List {
                        json: json_flag,
                        hosted,
                        role,
                        workspace,
                    })
                }
                "stop" => {
                    let jobs = parse_thread_bulk_args("stop", sub_extra)?;
                    if jobs.dry_run {
                        return Err("thread stop: --dry-run is not supported".into());
                    }
                    Mode::Thread(ThreadAction::Stop {
                        id: jobs.id,
                        all: jobs.all,
                        force: jobs.force,
                        role: jobs.role,
                        workspace: jobs.workspace,
                    })
                }
                "rm" => {
                    let jobs = parse_thread_bulk_args("rm", sub_extra)?;
                    Mode::Thread(ThreadAction::Delete {
                        id: jobs.id,
                        all: jobs.all,
                        force: jobs.force,
                        dry_run: jobs.dry_run,
                        role: jobs.role,
                        workspace: jobs.workspace,
                    })
                }
                _ => unreachable!("thread subcommands are closed"),
            }
        }
        "action" => Mode::Action(extra, json),
        "data" => Mode::Data(extra),
        "voice" if json || project.is_some() => {
            return Err("voice does not accept --json or --project".into());
        }
        "voice" => parse_voice(&extra)?,
        "computer" if json || project.is_some() => {
            return Err("computer does not accept --json or --project".into());
        }
        "computer" => parse_computer(&extra)?,
        "package" => Mode::Package(
            crate::commands::package::parse(&extra, project.as_deref())?,
            json,
        ),
        "extension" => Mode::Extension(extra),
        "update" => {
            let mut check = false;
            let mut version = None;
            for arg in &extra {
                let (name, inline) = split_flag(arg);
                match name {
                    "--check" => {
                        if inline.is_some() {
                            return Err("--check: does not take a value".into());
                        }
                        check = true;
                    }
                    "--version" | "-V" => {
                        return Err(
                            "--version: `nuo update` takes a target version positionally, e.g. \
                             `nuo update 0.0.109`"
                                .into(),
                        );
                    }
                    s if s.starts_with('-') => {
                        return Err(format!("unexpected argument '{s}' found for 'nuo update'"));
                    }
                    s => {
                        if version.is_some() {
                            return Err(format!(
                                "nuo update accepts a single target version, got '{s}'"
                            ));
                        }
                        version = Some(s.to_string());
                    }
                }
            }
            if check && version.is_some() {
                return Err(
                    "nuo update: --check and a target version are mutually exclusive".into(),
                );
            }
            if check {
                Mode::Update(UpdateAction::Check)
            } else {
                Mode::Update(UpdateAction::Install { version })
            }
        }
        "init" => match extra.as_slice() {
            [] => Mode::Init { dir: None },
            [dir] => Mode::Init {
                dir: Some(dir.clone()),
            },
            [bad, ..] => return unexpected(bad),
        },
        "completions" => match extra.as_slice() {
            [shell] => match Shell::from_name(shell) {
                Some(shell) => Mode::Completions(shell),
                None => {
                    return Err(format!(
                        "unknown shell '{shell}' (expected bash, zsh, or fish)"
                    ));
                }
            },
            [] => return Err("missing shell name (expected bash, zsh, or fish)".into()),
            [bad, ..] => return unexpected(bad),
        },
        "help" => Mode::Help(None),
        _ => unreachable!("closed command set"),
    };

    Ok(base(mode))
}

// Suggestions

/// clap-style "did you mean": an exact-prefix match first, then the
/// closest command within a small edit distance.
fn suggest_command(input: &str) -> Option<&'static str> {
    let index = command_index();
    if input.len() >= 2
        && let Some((_, canonical)) = index.iter().find(|(name, _)| name.starts_with(input))
    {
        return Some(canonical);
    }
    let tolerance = if input.len() >= 5 { 2 } else { 1 };
    index
        .iter()
        .filter(|(name, _)| levenshtein(input, name) <= tolerance)
        .min_by_key(|(name, _)| levenshtein(input, name))
        .map(|(_, canonical)| *canonical)
}

fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut curr = vec![0; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        curr[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            curr[j + 1] = (prev[j] + usize::from(ca != cb))
                .min(prev[j + 1] + 1)
                .min(curr[j] + 1);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[b.len()]
}

// Help (generated from the spec tables)

/// Per-command flag tables rendered into help. Kept as data so help and
/// completion share them.
fn command_flags(cmd: &str) -> &'static [(&'static str, &'static str)] {
    match cmd {
        "computer" => &[
            (
                "--consent",
                "allow observation by this provider for this session",
            ),
            ("--surface <FILE>", "local JSON form, up to 16 KiB"),
            (
                "--observe <ID>",
                "share a control with the provider (repeatable)",
            ),
            (
                "--operate <ID>",
                "allow proposed changes to a shared control (repeatable)",
            ),
        ],
        "voice" => &[
            (
                "--consent",
                "allow sending this input to the chosen provider for this call",
            ),
            ("--rate <Hz>", "16000 (default) or 24000"),
            (
                "--input <file|->",
                "raw 20 ms signed 16-bit LE mono frames (default stdin)",
            ),
            ("--output <file|->", "new raw PCM file (default stdout)"),
            (
                "--interrupt-after <frames>",
                "stop after writing this many reply frames",
            ),
        ],
        "status" => &[
            (
                "--check",
                "require compatible protocol, readiness and healthy storage",
            ),
            ("--ping", "time a session-free handshake"),
            ("--info", "show identity, version, protocol and phase"),
            ("--watch", "keep streaming live updates"),
            ("--json", "emit one JSON frame per update"),
            ("--all", "include idle sessions"),
            ("--diagnostic", "report discovery/lock/socket/log health"),
        ],
        "thread" => &[
            (
                "open [id]",
                "open interactive thread picker or attach by id",
            ),
            ("--agent <id>", "filter by agent id"),
            ("--workspace <path>", "filter by attached workspace path"),
            ("--hosted", "ls: only threads with a resident driver"),
            ("--dry-run", "rm: preview the filter and counts"),
            ("--force", "stop/rm: skip the destructive confirmation"),
        ],
        "update" => &[
            (
                "--check",
                "report whether a newer release exists, without installing",
            ),
            (
                "<version>",
                "install or roll back to an explicit version (e.g. 0.0.109)",
            ),
        ],
        _ => &[],
    }
}

/// The help text for a topic: `None` is the top-level help, a command
/// name its per-command text. Returns `None` for unknown topics.
pub fn help_text(topic: Option<&str>) -> Option<String> {
    let mut out = String::new();
    match topic {
        None => {
            out.push_str("nuo — terminal-first AI agent platform\n\n");
            if cfg!(feature = "interactive") {
                out.push_str(
                    "Usage: nuo [OPTIONS] [PROMPT]\n       nuo [OPTIONS] <COMMAND>\n\nCommands:\n",
                );
            } else {
                out.push_str("Management build. Prompt execution and the TUI require the interactive feature.\n\nUsage: nuo [OPTIONS] <COMMAND>\n\nCommands:\n");
            }
            let width = COMMANDS.iter().map(|s| s.name.len()).max().unwrap_or(0);
            for spec in COMMANDS {
                out.push_str(&format!("  {:<width$}  {}\n", spec.name, spec.about));
            }
            out.push_str("\nOptions:\n");
            if cfg!(feature = "interactive") {
                out.push_str(
                "  -t, --thread [ID]      attach to existing thread (opens picker if ID omitted)\n",
            );
                out.push_str(
                "      --headless         execute prompt non-interactively and stream to stdout\n",
            );
                out.push_str("  -p, --prompt <TEXT>    headless prompt or initial TUI input\n");
                out.push_str("  -i, --interactive      force interactive TUI mode\n");
                out.push_str("  -r, --agent <AGENT>    developer or installed agent\n");
                out.push_str(
                    "  -n, --new              open a blank thread instead of restoring the desk\n",
                );
                out.push_str("      --resume           resume the most recent matching thread\n");
                out.push_str(
                    "      --auto-approve     auto-approve permissions without confirmation\n",
                );
                out.push_str("      --no-confinement   disable workspace filesystem confinement\n");
            }
            out.push_str("      --project <PATH>   operate on the project at <PATH>\n");
            out.push_str("      --remote <ADDR>    connect to a remote server (e.g. wss://tunnel.domain.com, :9800)\n");
            out.push_str(
                "      --token <TOKEN>    authentication bearer token for remote server\n",
            );
            out.push_str("  -h, --help             print help ('nuo help <command>' for more)\n");
            out.push_str("  -V, --version          print the version and exit\n");
            out.push_str("\nEnvironment:\n");
            out.push_str(
                "  NUO_HOME              instance root for isolated execution (<dir>/nuo)\n",
            );
            out.push_str(
                "  NUO_PORT              override default server TCP port (default: 9800)\n",
            );
            out.push_str(
                "  NUO_TOKEN             fallback bearer token for remote server authentication\n",
            );
        }
        Some(topic) => {
            let spec = resolve(topic, COMMANDS)?;
            out.push_str(&format!("nuo {} — {}\n\n", spec.name, spec.about));
            out.push_str(&format!("Usage: nuo {}", spec.name));
            if spec.name == "voice" {
                out.push_str(" PROVIDER --consent [OPTIONS]\n");
            } else if spec.name == "computer" {
                out.push_str(
                    " PROVIDER --consent --surface FILE --observe ID [--operate ID ...]\n",
                );
            } else if let Some(subs) = subs_of(spec.name) {
                out.push_str(" [COMMAND]\n\nCommands:\n");
                let width = subs.iter().map(|s| s.name.len()).max().unwrap_or(0);
                for sub in subs {
                    out.push_str(&format!("  {:<width$}  {}\n", sub.name, sub.about));
                }
            } else {
                out.push('\n');
            }
            let flags = command_flags(spec.name);
            if !flags.is_empty() {
                out.push_str("\nOptions:\n");
                let width = flags.iter().map(|(f, _)| f.len()).max().unwrap_or(0);
                for (flag, about) in flags {
                    out.push_str(&format!("  {:<width$}  {about}\n", flag));
                }
            }
            if spec.name == "status" {
                out.push_str("\nUse --remote <ADDR> with NUO_TOKEN or --token <TOKEN> to inspect a remote server.\n");
                out.push_str("Local discovery is passive. Probes never create a thread. Use --json for automation.\n");
                out.push_str("Status accepts --watch, --all, and local-only --diagnostic.\n");
            }
            if spec.name == "action" {
                out.push_str(
                    "  nuo action [--remote ADDR] list [--json]\n  nuo action --setup [DIGEST PLAN SESSION [--prompt TEXT] [--set KEY=VALUE]... [--apply REVIEW_ID]] [--json]\n  nuo action --manage PLAN [pause|edit|resume|archive] [--set KEY=VALUE]... [--apply REVIEW_ID] [--json]\n  nuo action --manage PLAN answer --set wait=ID --set choice=LABEL [--apply REVIEW_ID] [--json]\n  nuo action --manage PLAN submit-form --set wait=ID --set field.KEY=VALUE... [--apply REVIEW_ID] [--json]\n  nuo action --manage PLAN cancel-wait --set wait=ID [--apply REVIEW_ID] [--json]\n  nuo action --inspect PLAN [--json]\n  nuo action [--remote ADDR] PLAN ACTION [EVENT_ID] [--json]\n",
                );
            }
            if spec.name == "data" {
                out.push_str(nuo_host::data::USAGE);
                out.push('\n');
            }
            if spec.name == "voice" {
                out.push_str(
                    "\nUse regular files or Unix pipes. Ctrl+C cancels capture and playback.\n",
                );
            }
            if spec.name == "computer" {
                out.push_str(
                    "\nUse approve TICKET to accept the displayed action, takeover for manual control,\n\
                     or finish to return the final JSON. Ctrl+C or EOF disconnects. Local IPC only.\n",
                );
            }
            if spec.name == "package" {
                out.push_str(crate::commands::package::USAGE);
            }
            if spec.name == "extension" {
                out.push_str(nuo_host::extensions::USAGE);
                out.push('\n');
            }
            if spec.name == "update" {
                out.push_str(
                    "\nStaged CLI downloads are checksum-verified before atomic replacement.\n",
                );
                out.push_str(
                    "The next invocation uses the new CLI. The server is managed separately.\n",
                );
                out.push_str(
                    "A Wire protocol change requires a paired Server and CLI deployment.\n",
                );
                out.push_str(
                    "\nA copy owned by Homebrew, Cargo, Nix, or an OS package manager is never\n",
                );
                out.push_str(
                    "overwritten in place; `nuo update` prints that manager's command instead.\n",
                );
            }
        }
    }
    Some(out)
}

fn subs_of(cmd: &str) -> Option<&'static [Spec]> {
    match cmd {
        "thread" => Some(THREAD_SUBS),
        _ => None,
    }
}

// Shell completions (generated from the same tables)

/// The static completion script for a shell.
pub fn completion_script(shell: Shell) -> String {
    match shell {
        Shell::Bash => bash_completion(),
        Shell::Zsh => zsh_completion(),
        Shell::Fish => fish_completion(),
    }
}

fn subs_and_flags(cmd: &str) -> (Vec<&'static str>, Vec<&'static str>) {
    let subs: Vec<&'static str> = subs_of(cmd)
        .map(|s| s.iter().map(|x| x.name).collect())
        .unwrap_or_default();
    let flags: Vec<&'static str> = command_flags(cmd)
        .iter()
        .filter_map(|(flag, _)| {
            // Strip the leading subcommand and the value placeholder; keep
            // the flag itself.
            let flag = flag.split(' ').next().unwrap_or(flag);
            flag.starts_with("--").then_some(flag)
        })
        .collect();
    (subs, flags)
}

fn bash_completion() -> String {
    let cmds: Vec<&str> = COMMANDS.iter().map(|s| s.name).collect();
    let mut cases = String::new();
    for spec in COMMANDS {
        let (subs, flags) = subs_and_flags(spec.name);
        let mut words = subs;
        words.extend(flags.iter().copied());
        words.push("--help");
        if !words.is_empty() {
            cases.push_str(&format!(
                "        {})\n            COMPREPLY=($(compgen -W \"{}\" -- \"$cur\")) ;;\n",
                spec.name,
                words.join(" ")
            ));
        }
    }
    format!(
        "# bash completion for nuo — eval \"$(nuo completions bash)\"\n\
         _nuo() {{\n\
         \x20   local cur cmd\n\
         \x20   cur=\"${{COMP_WORDS[COMP_CWORD]}}\"\n\
         \x20   cmd=\"${{COMP_WORDS[1]}}\"\n\
         \x20   if [[ $COMP_CWORD -eq 1 ]]; then\n\
         \x20       COMPREPLY=($(compgen -W \"{} --project --json -j --help --version\" -- \"$cur\"))\n\
         \x20       return 0\n\
         \x20   fi\n\
         \x20   case \"$cmd\" in\n{}\n\
         \x20   esac\n\
         }}\n\
         complete -F _nuo nuo\n",
        cmds.join(" "),
        cases
    )
}

fn zsh_completion() -> String {
    let mut cmds = String::new();
    for spec in COMMANDS {
        cmds.push_str(&format!("        '{}:{}'\n", spec.name, spec.about));
    }
    let mut cases = String::new();
    for spec in COMMANDS {
        let (subs, flags) = subs_and_flags(spec.name);
        if !subs.is_empty() {
            cases.push_str(&format!(
                "        {})\n            _describe 'subcommand' '({})' ;;\n",
                spec.name,
                subs.iter()
                    .map(|s| format!("{}:{}", s, subs_about(spec.name, s)))
                    .collect::<Vec<_>>()
                    .join(" ")
            ));
        }
        if !flags.is_empty() {
            cases.push_str(&format!(
                "        {})\n            _arguments '{}'\n            ;;\n",
                spec.name,
                flags.join("' '")
            ));
        }
    }
    format!(
        "#compdef nuo\n\
         # zsh completion for nuo — save as `_nuo` on $fpath\n\
         _nuo() {{\n\
         \x20   local -a cmds\n\
         \x20   cmds=(\n{}\n\
         \x20   )\n\
         \x20   if (( CURRENT == 2 )); then\n\
         \x20       _describe 'command' cmds\n\
         \x20       return\n\
         \x20   fi\n\
         \x20   case \"$words[2]\" in\n{}\
         \x20   esac\n\
         }}\n\
         _nuo \"$@\"\n",
        cmds, cases
    )
}

fn subs_about(cmd: &str, sub: &str) -> &'static str {
    subs_of(cmd)
        .and_then(|subs| subs.iter().find(|s| s.name == sub))
        .map(|s| s.about)
        .unwrap_or("")
}

fn fish_completion() -> String {
    let cmds: Vec<&str> = COMMANDS.iter().map(|s| s.name).collect();
    let mut out = format!(
        "# fish completion for nuo — save to ~/.config/fish/completions/nuo.fish\n\
         set -l cmds {}\n\
         complete -c nuo -n '__fish_use_subcommand' -f\n\
         complete -c nuo -n '__fish_use_subcommand' -a \"$cmds\"\n",
        cmds.join(" ")
    );
    for spec in COMMANDS {
        let (subs, flags) = subs_and_flags(spec.name);
        for sub in subs {
            out.push_str(&format!(
                "complete -c nuo -n '__fish_seen_subcommand_from {}' -f -a '{}' -d '{}'\n",
                spec.name,
                sub,
                subs_about(spec.name, sub)
            ));
        }
        for flag in flags {
            out.push_str(&format!(
                "complete -c nuo -n '__fish_seen_subcommand_from {}' -l '{}' -d 'flag'\n",
                spec.name,
                flag.trim_start_matches("--")
            ));
        }
    }
    out
}

// Tests

#[cfg(test)]
mod surface_tests {
    use super::*;

    fn parse(tokens: &[&str]) -> Result<CliArgs, String> {
        super::parse(
            &tokens
                .iter()
                .map(|token| token.to_string())
                .collect::<Vec<_>>(),
        )
    }

    #[test]
    fn computer_command_requires_consent_and_explicit_scope() {
        let base = ["computer", "studio-computer", "--surface", "form.json"];
        for flags in [
            vec!["--observe", "note"],
            vec!["--consent"],
            vec!["--consent=false", "--observe", "note"],
            vec!["--consent", "--observe", "note", "--consent"],
            vec!["--consent", "--observe", "note", "--surface", "other"],
            vec!["--consent", "--observe", "note", "--observe", "note"],
            vec!["--consent", "--observe", "note", "--operate", "hidden"],
            vec!["--consent", "--observe", "note", "--remote", "example"],
            vec!["--consent", "--observe", "note", "--auto-approve"],
            vec!["--consent", "--observe", "note", "--json"],
        ] {
            assert!(parse(&[&base[..], &flags].concat()).is_err());
        }
        let mut args = base.to_vec();
        args.extend(["--consent", "--observe", "note", "--observe=ready"]);
        // Leading interactive options must never turn a form command into a prompt.
        #[cfg(feature = "interactive")]
        assert!(parse(&[&["--remote", ":9810"][..], &args].concat()).is_err());
        let Mode::Computer(readonly) = parse(&args).unwrap().mode else {
            panic!("expected computer command")
        };
        assert!(readonly.operate.is_empty());
        args.extend(["--operate=ready", "--operate", "note"]);
        let Mode::Computer(options) = parse(&args).unwrap().mode else {
            panic!("expected computer command")
        };
        assert_eq!(options.observe, ["note", "ready"]);
        assert_eq!(options.operate, ["ready", "note"]);
        assert!(help_text(Some("computer")).unwrap().contains("takeover"));
    }

    #[test]
    fn voice_command_requires_explicit_consent_and_a_supported_rate() {
        for flags in [
            vec!["voice", "studio-voice"],
            vec!["voice", "studio-voice", "--consent=false"],
            vec!["voice", "studio-voice", "--consent", "--rate", "8000"],
            vec![
                "voice",
                "studio-voice",
                "--consent",
                "--interrupt-after",
                "0",
            ],
            vec!["voice", "studio-voice", "--consent", "--remote", "host"],
            vec!["voice", "studio-voice", "--consent", "--json"],
            vec!["voice", "studio-voice", "--consent", "--consent"],
        ] {
            assert!(parse(&flags).is_err());
        }
        let Mode::Voice(options) = parse(&[
            "voice",
            "studio-voice",
            "--consent",
            "--input",
            "-",
            "--output",
            "out.pcm",
            "--rate=24000",
            "--interrupt-after",
            "3",
        ])
        .unwrap()
        .mode
        else {
            panic!("expected voice")
        };
        assert_eq!(options.format.rate(), 24_000);
        assert_eq!(options.interrupt_after.unwrap().get(), 3);
        assert_eq!(options.output, PathBuf::from("out.pcm"));
        assert!(
            help_text(Some("voice"))
                .unwrap()
                .contains("PROVIDER --consent")
        );
    }

    #[test]
    fn data_command_preserves_stdin_and_literal_queries() {
        for args in [
            vec!["request", "-"],
            vec!["search", "manual", "退款 校验"],
            vec!["download", "id", "out"],
            vec![
                "media",
                "submit",
                "studio-media",
                "image",
                "id",
                "海边 日出",
            ],
            vec!["media", "download", "id", "preview.png"],
        ] {
            let mut tokens = vec!["data"];
            tokens.extend_from_slice(&args);
            assert_eq!(
                parse(&tokens).unwrap().mode,
                Mode::Data(args.into_iter().map(String::from).collect())
            );
        }
        assert!(help_text(Some("data")).unwrap().contains("data upload"));
        assert!(
            help_text(Some("data"))
                .unwrap()
                .contains("data media submit")
        );
    }

    #[test]
    fn bare_invocation_starts_interactive_tui() {
        assert!(matches!(parse(&[]).unwrap().mode, Mode::Interactive(_)));
    }

    /// scaffolding a project is a CLI verb, not a composer spelling.
    #[test]
    fn init_verb_takes_an_optional_directory() {
        assert_eq!(parse(&["init"]).unwrap().mode, Mode::Init { dir: None });
        assert_eq!(
            parse(&["init", "/tmp/project"]).unwrap().mode,
            Mode::Init {
                dir: Some("/tmp/project".to_string())
            }
        );
        assert!(parse(&["init", "a", "b"]).is_err());
    }

    #[test]
    fn update_verb_parses_into_its_three_shapes() {
        // Bare: install the newest release.
        assert!(matches!(
            parse(&["update"]).unwrap().mode,
            Mode::Update(UpdateAction::Install { version: None })
        ));
        // `--check` and its `upgrade` alias are the probe-only form.
        assert!(matches!(
            parse(&["update", "--check"]).unwrap().mode,
            Mode::Update(UpdateAction::Check)
        ));
        assert!(matches!(
            parse(&["upgrade", "--check"]).unwrap().mode,
            Mode::Update(UpdateAction::Check)
        ));
        // A positional version is a pin or a rollback.
        assert!(matches!(
            parse(&["update", "0.0.109"]).unwrap().mode,
            Mode::Update(UpdateAction::Install { version: Some(v) }) if v == "0.0.109"
        ));
    }

    #[test]
    fn update_rejects_ambiguous_or_malformed_invocations() {
        let err = parse(&["update", "--check", "0.0.109"]).unwrap_err();
        assert!(err.contains("mutually exclusive"), "{err}");

        let err = parse(&["update", "0.0.109", "0.0.110"]).unwrap_err();
        assert!(err.contains("single target version"), "{err}");

        // `-V` is the global version flag and wins over any subcommand, which is
        // the same precedence every other verb observes.
        assert!(matches!(
            parse(&["update", "-V"]).unwrap().mode,
            Mode::Version
        ));

        let err = parse(&["update", "--bogus"]).unwrap_err();
        assert!(err.contains("unexpected argument"), "{err}");
    }

    #[test]
    fn prompt_options_match_the_compiled_runner() {
        let help = help_text(None).unwrap();
        assert_eq!(help.contains("--headless"), cfg!(feature = "interactive"));
        assert_eq!(help.contains("[PROMPT]"), cfg!(feature = "interactive"));
    }

    #[test]
    fn update_advertises_its_flags_in_help_and_completion() {
        let help = help_text(Some("update")).expect("update has help");
        assert!(help.contains("--check"), "{help}");
        assert!(help.contains("<version>"), "{help}");
        assert!(help.contains("Staged"), "{help}");

        let completion = completion_script(Shell::Bash);
        assert!(completion.contains("update"), "{completion}");
    }

    #[test]
    fn status_probes_are_exclusive_and_admin_words_never_become_prompts() {
        for command in ["server", "service", "plugin"] {
            for verb in ["start", "stop", "check", "install", "approve", "--help"] {
                assert!(parse(&[command, verb]).is_err());
            }
        }
        for flag in ["--ping", "--info", "--check"] {
            assert!(matches!(
                parse(&[
                    "status", "--remote", ":9876", flag, "--token", "secret", "--json"
                ])
                .unwrap()
                .mode,
                Mode::Status(StatusAction::Probe { .. })
            ));
        }
        for args in [
            ["--check", "--watch"],
            ["--ping", "--info"],
            ["--check", "--check"],
            ["--info", "--all"],
        ] {
            assert!(parse(&["status", args[0], args[1]]).is_err());
        }
        assert!(parse(&["status", "--check", "--token", "secret"]).is_err());
        assert!(parse(&["status", "--remote", ":1", "--token", "x", "--diagnostic"]).is_err());
    }

    #[test]
    fn top_level_status_parses() {
        assert!(matches!(
            parse(&["status"]).unwrap().mode,
            Mode::Status(StatusAction::Status { .. })
        ));
    }

    #[cfg(feature = "interactive")]
    #[test]
    fn legacy_and_scene_commands_are_eradicated() {
        // serve, start, stop, doctor, auth, quota are unrecognized as commands
        assert!(parse(&["serve"]).is_err());
        assert!(parse(&["doctor"]).is_err());
        assert!(parse(&["auth"]).is_err());
        assert!(parse(&["quota"]).is_err());
        assert!(parse(&["context"]).is_err());
    }

    #[test]
    fn run_command_is_retired_in_favor_of_headless() {
        let err = parse(&["run", "hello"]).unwrap_err();
        assert!(err.contains("'run' was removed in favor of '--headless'"));
    }

    #[test]
    fn pseudo_crud_commands_are_retired_with_guidance() {
        let mcp_err = parse(&["mcp", "ls"]).unwrap_err();
        assert!(mcp_err.contains("'mcp' CLI commands were removed"));

        let config_err = parse(&["config", "ls"]).unwrap_err();
        assert!(config_err.contains("'config' CLI commands were removed"));

        let skill_err = parse(&["skill", "ls"]).unwrap_err();
        assert!(skill_err.contains("'skill' CLI commands were removed"));

        let resume_err = parse(&["resume"]).unwrap_err();
        assert!(resume_err.contains("'resume' was unified into 'nuo -t' / 'nuo thread'"));
    }

    #[test]
    fn thread_verbs_parse_and_legacy_session_is_retired() {
        assert!(matches!(
            parse(&["thread", "rm", "thr-0123"]).unwrap().mode,
            Mode::Thread(ThreadAction::Delete {
                id: Some(ref id),
                all: false,
                force: false,
                dry_run: false,
                role: None,
                workspace: None,
            }) if id == "thr-0123"
        ));
        assert!(matches!(
            parse(&["thread", "rm", "--all"]).unwrap().mode,
            Mode::Thread(ThreadAction::Delete {
                id: None,
                all: true,
                force: false,
                dry_run: false,
                role: None,
                workspace: None,
            })
        ));
        assert!(matches!(
            parse(&["thread", "rm", "--force", "--all", "--role", "philosophist"])
                .unwrap()
                .mode,
            Mode::Thread(ThreadAction::Delete {
                id: None,
                all: true,
                force: true,
                dry_run: false,
                role: Some(ref role),
                workspace: None,
            }) if role == "philosophist"
        ));
        assert!(matches!(
            parse(&[
                "thread",
                "stop",
                "--all",
                "--role",
                "developer",
                "--workspace",
                "/repo/b",
            ])
            .unwrap()
            .mode,
            Mode::Thread(ThreadAction::Stop {
                id: None,
                all: true,
                force: false,
                role: Some(ref role),
                workspace: Some(ref path),
            }) if role == "developer" && path == std::path::Path::new("/repo/b")
        ));
        assert!(matches!(
            parse(&["thread", "rm", "--all", "--workspace", "/repo/b"])
                .unwrap()
                .mode,
            Mode::Thread(ThreadAction::Delete {
                id: None,
                all: true,
                force: false,
                dry_run: false,
                role: None,
                workspace: Some(ref path),
            }) if path == std::path::Path::new("/repo/b")
        ));
        assert!(
            parse(&["thread", "rm", "--all", "thr-0123"])
                .unwrap_err()
                .contains("mutually exclusive")
        );
        assert!(
            parse(&["thread", "rm", "--force"])
                .unwrap_err()
                .contains("only valid with --all")
        );
        assert!(matches!(
            parse(&["thread", "ls"]).unwrap().mode,
            Mode::Thread(ThreadAction::List {
                hosted: false,
                json: false,
                role: None,
                workspace: None,
            })
        ));
        // Bare `nuo thread` defaults to interactive Thread Picker
        assert!(matches!(
            parse(&["thread"]).unwrap().mode,
            Mode::Thread(ThreadAction::Open {
                id: None,
                role: None
            })
        ));
        assert!(matches!(
            parse(&["thread", "open"]).unwrap().mode,
            Mode::Thread(ThreadAction::Open {
                id: None,
                role: None
            })
        ));
        assert!(matches!(
            parse(&["thread", "open", "thr-0123"]).unwrap().mode,
            Mode::Thread(ThreadAction::Open { id: Some(ref id), role: None }) if id == "thr-0123"
        ));
        assert!(matches!(
            parse(&["thread", "open", "--agent", "philosophist"]).unwrap().mode,
            Mode::Thread(ThreadAction::Open {
                id: None,
                role: Some(ref role),
            }) if role == "philosophist"
        ));
        assert!(matches!(
            parse(&["thread", "list", "--json", "--agent=philosophist"])
                .unwrap()
                .mode,
            Mode::Thread(ThreadAction::List {
                hosted: false,
                json: true,
                role: Some(ref role),
                workspace: None,
            }) if role == "philosophist"
        ));
        assert!(matches!(
            parse(&["thread", "ls", "--workspace=/repo/b"])
                .unwrap()
                .mode,
            Mode::Thread(ThreadAction::List {
                hosted: false,
                json: false,
                role: None,
                workspace: Some(ref path),
            }) if path == std::path::Path::new("/repo/b")
        ));
        assert!(matches!(
            parse(&["thread", "ls", "--role=developer", "--workspace=/repo/b"])
                .unwrap()
                .mode,
            Mode::Thread(ThreadAction::List {
                hosted: false,
                json: false,
                role: Some(ref role),
                workspace: Some(ref path),
            }) if role == "developer" && path == std::path::Path::new("/repo/b")
        ));
        let session_err = parse(&["session", "rm", "thr-0123"]).unwrap_err();
        assert!(session_err.contains("'session' was removed in favor of 'nuo thread'"));
    }

    #[cfg(feature = "interactive")]
    #[test]
    fn headless_and_thread_flags_route_interactively() {
        let parsed = parse(&["--headless", "-p", "fix it"]).unwrap();
        let Mode::Interactive(args) = parsed.mode else {
            panic!("expected Interactive mode");
        };
        let tui = nuo::shell::cli::parse(&args).unwrap();
        assert!(tui.headless);
        assert_eq!(tui.prompt.as_deref(), Some("fix it"));

        let parsed_thread = parse(&["-t"]).unwrap();
        let Mode::Interactive(args) = parsed_thread.mode else {
            panic!("expected Interactive mode");
        };
        let tui = nuo::shell::cli::parse(&args).unwrap();
        assert_eq!(tui.thread, Some(None));
    }
}

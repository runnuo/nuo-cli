#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

use crate::shell::cli::{self, TuiCliArgs, TuiMode};
use crate::shell::client;
use crate::shell::headless;
use std::path::PathBuf;
use std::time::Duration;

/// Local UDS/loopback daemon restarts settle quickly: 10 short attempts
/// (~2.5 s total) catch an in-place server replacement without stalling on a
/// dead host ( `[INV-RESILIENCE-04]`).
const LOCAL_RELINK_MAX_ATTEMPTS: u32 = 10;

/// Remote WebSocket links ride public/wireless networks where a Wi-Fi handoff
/// or brief carrier drop easily lasts 10–60 s. 20 stepped-backoff attempts
/// (`0.5s -> 1s -> 2.5s -> 5s -> 10s...` with equal jitter, ~2.5 min total)
/// survive transient outages while remaining cancellable via `Esc`/`Ctrl+C`
/// ( `[INV-RESILIENCE-04]`).
const REMOTE_RELINK_MAX_ATTEMPTS: u32 = 20;
const REMOTE_RELINK_BASE_MS: u64 = 500;
const REMOTE_RELINK_MAX_MS: u64 = 10_000;

/// Staying attached for at least this long proves the previous relink
/// converged, so a later link drop starts from a fresh relink budget instead of
/// accumulating across an hours-long session.
pub(crate) const RELINK_STABILITY_WINDOW: Duration = Duration::from_secs(5);

/// Compute the backoff delay (in milliseconds) before relink attempt `attempt`
/// (1-based), or `None` once the budget is exhausted (
/// `[INV-RESILIENCE-04]`).
pub(crate) fn relink_delay_ms(
    is_remote: bool,
    attempt: u32,
    roll: impl Fn(u64) -> u64,
) -> Option<u64> {
    if is_remote {
        if attempt == 0 || attempt > REMOTE_RELINK_MAX_ATTEMPTS {
            return None;
        }
        let exp = attempt.saturating_sub(1).min(20);
        let base = REMOTE_RELINK_BASE_MS
            .saturating_mul(1u64 << exp)
            .min(REMOTE_RELINK_MAX_MS);
        let half = base / 2;
        let jitter = if half == 0 { 0 } else { roll(half) };
        Some(half.saturating_add(jitter))
    } else {
        if attempt == 0 || attempt > LOCAL_RELINK_MAX_ATTEMPTS {
            return None;
        }
        if attempt == 1 {
            Some(0)
        } else {
            Some(((attempt as u64) * 50).min(500))
        }
    }
}

pub async fn run_cli_args(raw_args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let parsed = match cli::parse(raw_args) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("nuo: {error}\n\nRun 'nuo --help' for more information.");
            std::process::exit(2);
        }
    };
    run_with_options(parsed).await
}

pub async fn run_with_options(mut parsed: TuiCliArgs) -> Result<(), Box<dyn std::error::Error>> {
    use std::io::{self, IsTerminal, Read};
    let stdin_input = if !io::stdin().is_terminal() {
        let mut buffer = String::new();
        if io::stdin().read_to_string(&mut buffer).is_ok() {
            let trimmed = buffer.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_string())
        } else {
            None
        }
    } else {
        None
    };
    if let Some(piped) = stdin_input {
        match &mut parsed.mode {
            TuiMode::Fresh | TuiMode::Run { .. } => {
                let joined = match parsed.prompt.take() {
                    Some(existing) => format!("{existing}\n\n--- Standard Input ---\n{piped}"),
                    None => piped,
                };
                parsed.prompt = Some(joined);
            }
            _ => {}
        }
    }

    if matches!(parsed.mode, TuiMode::Fresh) && !parsed.interactive {
        let stdout_is_tty = io::stdout().is_terminal();
        if parsed.headless
            || parsed.prompt_from_flag
            || parsed.json
            || (parsed.prompt.is_some() && !stdout_is_tty)
        {
            parsed.mode = TuiMode::Run {
                prompt: parsed.prompt.clone().unwrap_or_default(),
            };
        }
    }

    let TuiCliArgs {
        mode,
        project: project_override,
        unattended: unattended_at_start,
        role,
        resume,
        no_confinement,
        interactive,
        prompt,
        json: _,
        remote,
        token,
        port,
        new_thread,
        ..
    } = parsed;
    let confined_at_start = !no_confinement;

    match mode {
        TuiMode::Version => {
            println!("nuo {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        TuiMode::Help(topic) => {
            if let Some(text) = cli::help_text(topic.as_deref()) {
                print!("{text}");
            }
            Ok(())
        }
        TuiMode::Completions(shell) => {
            print!("{}", cli::completion_script(shell));
            Ok(())
        }
        TuiMode::Dashboard => {
            run_dashboard(
                project_override,
                unattended_at_start,
                confined_at_start,
                port,
                remote,
                token,
            )
            .await
        }
        TuiMode::Settings { category } => {
            let cat_str = category.or_else(|| {
                std::env::var("NUO_SETTINGS_NAV")
                    .or_else(|_| std::env::var("NUO_SETTINGS_CATEGORY"))
                    .ok()
            });
            let cat = cat_str.filter(|s| !s.is_empty());
            run_attached(
                None,
                true,
                project_override,
                unattended_at_start,
                confined_at_start,
                role.clone(),
                resume,
                crate::shell::StartupOverlay::Settings { category: cat },
                prompt,
                port,
                remote,
                token,
            )
            .await
        }
        TuiMode::Attach { id } => {
            let overlay = if id.is_none() {
                crate::shell::StartupOverlay::SessionsPicker
            } else {
                crate::shell::StartupOverlay::resolve_from_env()
                    .unwrap_or(crate::shell::StartupOverlay::None)
            };
            run_attached(
                id,
                false,
                project_override,
                unattended_at_start,
                confined_at_start,
                role.clone(),
                resume,
                overlay,
                prompt,
                port,
                remote,
                token,
            )
            .await
        }
        TuiMode::Run { prompt } => {
            if interactive {
                let overlay = crate::shell::StartupOverlay::resolve_from_env()
                    .unwrap_or(crate::shell::StartupOverlay::None);
                run_attached(
                    None,
                    true,
                    project_override,
                    unattended_at_start,
                    confined_at_start,
                    role.clone(),
                    resume,
                    overlay,
                    Some(prompt),
                    port,
                    remote,
                    token,
                )
                .await
            } else {
                headless::run_headless(
                    prompt,
                    parsed.json,
                    project_override,
                    unattended_at_start,
                    confined_at_start,
                    role.clone(),
                    resume,
                    remote,
                    token,
                )
                .await
            }
        }
        TuiMode::Fresh => {
            let overlay = crate::shell::StartupOverlay::resolve_from_env()
                .unwrap_or(crate::shell::StartupOverlay::None);
            let explicit_new = new_thread || prompt.is_some();
            run_attached(
                None,
                explicit_new,
                project_override,
                unattended_at_start,
                confined_at_start,
                role.clone(),
                resume,
                overlay,
                prompt,
                port,
                remote,
                token,
            )
            .await
        }
    }
}

pub async fn run_dashboard(
    project_override: Option<PathBuf>,
    unattended_at_start: bool,
    confined_at_start: bool,
    explicit_port: Option<u16>,
    remote: Option<String>,
    token: Option<String>,
) -> Result<(), Box<dyn std::error::Error>> {
    // `[INV-SRVPHASE-02]`: the session-free Hello handshake allows
    // opening the Dashboard directly without forcing a dummy carrier thread.
    run_attached(
        None,
        false,
        project_override,
        unattended_at_start,
        confined_at_start,
        None,
        false,
        crate::shell::StartupOverlay::Dashboard,
        None,
        explicit_port,
        remote,
        token,
    )
    .await
}

/// Retire the preserved tab that represents `gone_id` ( `[INV-ATTACH-02]`).
#[cfg(test)]
pub(crate) fn retire_preserved_tab(
    tabs: &mut Option<Vec<crate::shell::surfaces::ClientTab>>,
    gone_id: &str,
) -> bool {
    let Some(tabs) = tabs.as_mut() else {
        return false;
    };
    let before = tabs.len();
    tabs.retain(|tab| tab.thread_id() != Some(gone_id));
    tabs.len() != before
}

pub(crate) fn relink_max_attempts(target_server: &client::ClientTarget) -> (bool, u32) {
    let is_remote = matches!(target_server, client::ClientTarget::Remote(_));
    let limit = if is_remote {
        REMOTE_RELINK_MAX_ATTEMPTS
    } else {
        LOCAL_RELINK_MAX_ATTEMPTS
    };
    (is_remote, limit)
}

/// Render the two-line `nuo` wordmark in the Nuo-mask mineral triad
/// (cinnabar `n`, ochre gold `u`, malachite green `o`), degrading cleanly
/// across terminal color capabilities.
fn epilogue_logo(color: graticule::ColorStandard) -> String {
    const RESET: &str = "\x1b[0m";
    let (cinnabar, ochre, malachite) = match color {
        graticule::ColorStandard::DirectColor => (
            "\x1b[38;2;196;92;76m",
            "\x1b[38;2;181;149;93m",
            "\x1b[38;2;106;153;120m",
        ),
        graticule::ColorStandard::Indexed256 => {
            ("\x1b[38;5;167m", "\x1b[38;5;179m", "\x1b[38;5;108m")
        }
        graticule::ColorStandard::Ansi16 => ("\x1b[31m", "\x1b[33m", "\x1b[32m"),
        graticule::ColorStandard::Monochrome => {
            return String::from("╭─╮ ╷ ╷ ╭─╮\n╵ ╵ ╰─╯ ╰─╯");
        }
    };
    format!(
        "{cinnabar}╭─╮{RESET} {ochre}╷ ╷{RESET} {malachite}╭─╮{RESET}\n\
         {cinnabar}╵ ╵{RESET} {ochre}╰─╯{RESET} {malachite}╰─╯{RESET}"
    )
}

fn detach_epilogue(
    tabs: &[crate::shell::surfaces::ClientTab],
    remote: Option<&str>,
    color: graticule::ColorStandard,
) -> String {
    use nuo_view::disclosure::renderers::base::truncate_to_width;
    use std::fmt::Write;

    let mut output = epilogue_logo(color);
    let mut command = String::from("nuo");
    if let Some(endpoint) = remote {
        let _ = write!(command, " --remote {}", shell_argument(endpoint));
    }
    for tab in tabs {
        let Some(id) = tab.thread_id().filter(|id| !id.is_empty()) else {
            continue;
        };
        let title = tab.label().replace(char::is_control, " ");
        let title = truncate_to_width(title.trim(), 72);
        let flag = if id.starts_with('-') {
            "--thread="
        } else {
            "-t "
        };
        let _ = write!(
            output,
            "\n- {title}\n  {command} {flag}{}",
            shell_argument(id)
        );
    }
    output
}

// Keep ordinary IDs unquoted and prevent shell expansion in copied commands.
fn shell_argument(value: &str) -> String {
    if value
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"._-:/".contains(&b))
    {
        value.to_owned()
    } else {
        format!(
            "'{}'",
            value.replace(char::is_control, " ").replace('\'', "'\\''")
        )
    }
}

/// Tabs to re-mount on startup, populated exclusively from an in-place
/// `/restart` [`Handoff`](crate::continuity::handoff::Handoff) ticket.
///
/// Cold starts always open clean (`RestorePlan::none()`).
#[derive(Debug, Default)]
pub(crate) struct RestorePlan {
    /// Threads to re-mount, in tab order, excluding the focused one (which the
    /// initial subscribe mounts).
    pub extra_tabs: Vec<String>,
    /// The thread to subscribe first.
    pub active: Option<String>,
}

impl RestorePlan {
    /// A cold start: nothing is restored.
    fn none() -> Self {
        Self::default()
    }

    fn focus_thread(&self) -> Option<&str> {
        self.active.as_deref()
    }

    /// Build a restore plan from a consumed `/restart` handoff ticket.
    fn from_handoff(ticket: Option<crate::continuity::handoff::Handoff>) -> Self {
        let Some(ticket) = ticket else {
            return Self::none();
        };
        let active = ticket
            .active_thread
            .filter(|id| !id.is_empty())
            .or_else(|| {
                ticket
                    .open_threads
                    .iter()
                    .find(|id| !id.is_empty())
                    .cloned()
            });
        Self {
            extra_tabs: split_extra_tabs(&ticket.open_threads, active.as_deref()),
            active,
        }
    }
}

/// Everything except the focused tab, which the initial subscribe mounts.
fn split_extra_tabs(open: &[String], active: Option<&str>) -> Vec<String> {
    open.iter()
        .filter(|id| Some(id.as_str()) != active)
        .cloned()
        .collect()
}

/// Launch the interactive TUI with a single `App` lifetime owned by
/// `supervisor::spawn_connection_supervisor`:
/// discovery, server startup, `Hello -> ServerHello`, live `ServerPhase`
/// observation, thread subscription, and link-drop reconnection all happen
/// in-place without tearing down `App` or smuggling tab state across loops.
/// Resolve the client's workspace scope for a launch.
///
/// Local launches share the server's filesystem: a relative `--project` is
/// anchored to local `cwd`, and an omitted `--project` defaults to local `cwd`.
/// Remote launches never consult the local `cwd` — only an explicit `--project`
/// naming an absolute path on the remote server is carried forward.
fn resolve_project_scope(
    is_remote: bool,
    project_override: Option<PathBuf>,
    local_cwd: Option<PathBuf>,
) -> Option<PathBuf> {
    if is_remote {
        project_override
    } else {
        match (project_override, local_cwd) {
            (Some(p), Some(cwd)) if p.is_relative() => Some(cwd.join(p)),
            (Some(p), _) => Some(p),
            (None, cwd) => cwd,
        }
    }
}

/// Resolve the initial `Subscribe` target.
///
/// Precedence:
/// 1. An in-place `/restart` handoff ticket (`restore_focus`) always wins —
///    `/restart` replays launch flags (`-t <id>`, `--new`, …), so the ticket is
///    the authoritative record of what this window had open (`[INV-HANDOFF-04]`).
/// 2. Explicit target (`-t <id>`, `--new`, picker).
/// 3. Bare cold start: always a fresh thread.
fn resolve_initial_target(
    restore_focus: Option<&str>,
    session_id: Option<String>,
    fresh: bool,
    wants_picker: bool,
    init_options: &client::ThreadInitOptions,
) -> nuo_protocol::ThreadTarget {
    if let Some(id) = restore_focus {
        return nuo_protocol::ThreadTarget::Attach {
            id: Some(id.to_string()),
        };
    }
    match session_id {
        Some(id) => nuo_protocol::ThreadTarget::Attach { id: Some(id) },
        None if fresh => nuo_protocol::ThreadTarget::New {
            options: (!init_options.is_default()).then_some(init_options.clone()),
        },
        None if wants_picker => nuo_protocol::ThreadTarget::Picker {
            options: Some(init_options.clone()),
        },
        None => nuo_protocol::ThreadTarget::New {
            options: (!init_options.is_default()).then_some(init_options.clone()),
        },
    }
}

/// Whether a cold launch should start on a browser-style Blank Tab instead of
/// eagerly creating a thread on the server.
///
/// Bare `nuo` (no explicit thread target, `--new`, `--resume`, initial prompt,
/// startup overlay, or `/restart` handoff ticket) opens a Blank Tab so the user
/// can launch with their last conversation mode, browse threads, open settings,
/// or read the Help manual.
fn should_start_on_blank_tab(
    initial_overlay: &crate::shell::StartupOverlay,
    session_id: Option<&str>,
    fresh: bool,
    resume: bool,
    initial_prompt: Option<&str>,
    restore_focus: Option<&str>,
) -> bool {
    matches!(initial_overlay, crate::shell::StartupOverlay::None)
        && session_id.is_none()
        && !fresh
        && !resume
        && initial_prompt.is_none()
        && restore_focus.is_none()
}

/// Whether a bare remote launch should land directly on the remote Dashboard
/// instead of silently spawning a fresh thread without a workspace.
fn should_land_on_remote_dashboard(
    is_remote: bool,
    initial_overlay: &crate::shell::StartupOverlay,
    session_id: Option<&str>,
    fresh: bool,
    project_scope: Option<&std::path::Path>,
    initial_prompt: Option<&str>,
    restore_focus: Option<&str>,
) -> bool {
    is_remote
        && matches!(initial_overlay, crate::shell::StartupOverlay::None)
        && session_id.is_none()
        && !fresh
        && project_scope.is_none()
        && initial_prompt.is_none()
        && restore_focus.is_none()
}

#[allow(clippy::too_many_arguments)]
pub async fn run_attached(
    session_id: Option<String>,
    fresh: bool,
    project_override: Option<PathBuf>,
    unattended_at_start: bool,
    confined_at_start: bool,
    role: Option<String>,
    resume: bool,
    mut initial_overlay: crate::shell::StartupOverlay,
    initial_prompt: Option<String>,
    explicit_port: Option<u16>,
    remote: Option<String>,
    token: Option<String>,
) -> Result<(), Box<dyn std::error::Error>> {
    let init_options = client::ThreadInitOptions::new(unattended_at_start, confined_at_start)
        .with_role(role.clone())
        .with_resume(resume);
    let is_remote = remote.is_some();
    let project_scope = resolve_project_scope(
        is_remote,
        project_override.clone(),
        std::env::current_dir().ok(),
    );
    let dashboard_only_launch = matches!(initial_overlay, crate::shell::StartupOverlay::Dashboard)
        && session_id.is_none()
        && !fresh;
    // `nuo attach` with no id asks for the picker.
    let wants_picker = matches!(
        initial_overlay,
        crate::shell::StartupOverlay::SessionsPicker
    );

    // `[INV-CONT-07]` / `[INV-HANDOFF-04]`: the ticket is
    // consumed unconditionally on every interactive launch. A `/restart`
    // replays the launch flags (`-t <id>`, `--new`, `--role`, …), so a window
    // restarted from an explicit target arrives with *both* a ticket and an
    // explicit request — and the ticket is the authoritative record of what
    // that window had open. Leaving it unconsumed would leak `NUO_HANDOFF_FILE`
    // into child processes and lose every tab except the replayed one.
    crate::continuity::handoff::sweep_stale(
        &nuo_host::paths::for_app(nuo_host::paths::CLI_APP_NAME).handoffs_dir(),
    );
    let ticket = crate::continuity::handoff::take_from_env();
    let restore = RestorePlan::from_handoff(ticket);

    let remote_dashboard_landing = should_land_on_remote_dashboard(
        is_remote,
        &initial_overlay,
        session_id.as_deref(),
        fresh,
        project_scope.as_deref(),
        initial_prompt.as_deref(),
        restore.focus_thread(),
    );
    if remote_dashboard_landing {
        initial_overlay = crate::shell::StartupOverlay::Dashboard;
    }

    let blank_tab_landing = should_start_on_blank_tab(
        &initial_overlay,
        session_id.as_deref(),
        fresh,
        resume,
        initial_prompt.as_deref(),
        restore.focus_thread(),
    );

    let initial_subscribe =
        if dashboard_only_launch || remote_dashboard_landing || blank_tab_landing {
            None
        } else {
            let target = resolve_initial_target(
                restore.focus_thread(),
                session_id,
                fresh,
                wants_picker,
                &init_options,
            );
            Some((target, project_scope.clone()))
        };

    let profile = crate::shell::terminal::detect_terminal_profile();
    let mut session_guard = crate::shell::terminal::enter_terminal(&profile)?;
    crate::shell::terminal::spawn_signal_guard();
    crate::shell::ensure_panic_hook();

    let stdout = std::io::stdout();
    let backend = graticule::Backend::new(stdout).with_profile(profile);
    let mut terminal = graticule::live_terminal(backend);
    let mut input = crate::shell::event_loop::input_reader::InputSource::spawn()?;
    let tui_config = crate::shell::config::load_tui_config();
    let history_dedup = tui_config.input_history.dedup;

    let (outcome, resolved_target) = crate::shell::run_supervised_tui(
        &mut terminal,
        &mut input,
        crate::shell::SupervisedTuiLaunch {
            remote,
            token,
            explicit_port,
            initial_subscribe,
            initial_init_options: init_options,
            project_scope,
            startup_overlay: initial_overlay,
            initial_prompt,
            tui_config,
            restore,
        },
    )
    .await?;

    // Capture the open tabs before the outcome is consumed by the history flush:
    // a restart must not depend on whether the link was still up at exit.
    let restart = outcome.restart_requested;
    let restart_signature = tabs_signature(&outcome);

    if !outcome.active_session_id.is_empty()
        && let Some(exit_tx) = outcome.exit_tx
        && let Err(error) = exit_tx.try_send(client::ClientOutbound::Request {
            thread_id: Some(outcome.active_session_id.clone()),
            request: nuo_protocol::AgentRequest::RecordInputHistory {
                entries: outcome.history,
                dedup: history_dedup,
            },
        })
    {
        tracing::error!(%error, "server link lost before exit history flush");
    }

    session_guard.restore();

    // an in-place restart happens here, and only here — after the
    // terminal is restored and the drafts sealed. Replacing the image any
    // earlier would leave the successor re-entering raw mode over a
    // half-restored screen.
    if restart {
        return restart_in_place(restart_signature);
    }

    if let Some(target) = resolved_target {
        use std::io::IsTerminal;
        if std::io::stderr().is_terminal() {
            let remote = match target {
                client::ClientTarget::Remote(server) => Some(server.endpoint_display()),
                client::ClientTarget::Local(_) => None,
            };
            let tabs = outcome.tabs.as_deref().unwrap_or_default();
            let color = if std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty()) {
                graticule::ColorStandard::Monochrome
            } else {
                profile.color_standard
            };
            eprintln!("{}", detach_epilogue(tabs, remote.as_deref(), color));
        } else {
            eprintln!("nuo: detached");
        }
    }
    Ok(())
}

/// Replace this process's image in place, handing the window to the successor
/// ( `[INV-HANDOFF-04]`, `[INV-HANDOFF-05]`).
///
/// On Unix this is a real `exec`: same PID, same TTY, same tmux pane, no
/// return to the parent shell. Windows has no `exec`, so it spawns the
/// installed image with inherited stdio and exits.
fn restart_in_place(
    (open_threads, active_thread): (Vec<String>, Option<String>),
) -> Result<(), Box<dyn std::error::Error>> {
    use crate::continuity::handoff;

    let ticket = handoff::Handoff::new(open_threads, active_thread).with_launch_args(
        handoff::launch_context_args(&std::env::args().skip(1).collect::<Vec<String>>()),
    );
    let path = handoff::write(
        &nuo_host::paths::for_app(nuo_host::paths::CLI_APP_NAME).handoffs_dir(),
        &ticket,
    )?;
    let program = std::env::current_exe()?;

    eprintln!("nuo: restarting in place…");

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let error = std::process::Command::new(&program)
            .args(&ticket.launch_args)
            .env(handoff::HANDOFF_ENV, &path)
            .exec();
        // `exec` only returns on failure; leave the ticket for the operator's
        // next shell-driven launch rather than lying about a restart.
        Err(format!(
            "could not replace this process with {}: {error}",
            program.display()
        )
        .into())
    }

    #[cfg(not(unix))]
    {
        let status = std::process::Command::new(&program)
            .args(&ticket.launch_args)
            .env(handoff::HANDOFF_ENV, &path)
            .status()?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("the restarted nuo exited with {status}").into())
        }
    }
}

/// The open thread tabs and focused thread of a finished session.
fn tabs_signature(outcome: &crate::shell::TuiOutcome) -> (Vec<String>, Option<String>) {
    let tabs = outcome.tabs.as_deref().unwrap_or(&[]);
    let open: Vec<String> = tabs
        .iter()
        .filter_map(|tab| tab.thread_id())
        .map(str::to_string)
        .collect();
    let active = (!outcome.active_session_id.is_empty())
        .then(|| outcome.active_session_id.clone())
        .filter(|id| open.contains(id))
        .or_else(|| open.first().cloned());
    (open, active)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detach_lists_only_open_threads_in_tab_order() {
        use crate::shell::surfaces::ClientTab;
        let tabs = [
            ClientTab::dashboard(),
            ClientTab::thread("abc-123", Some("退出提示")),
            ClientTab::settings(),
            ClientTab::thread("def-456", Some("Review\nchanges")),
        ];
        let logo = "╭─╮ ╷ ╷ ╭─╮\n╵ ╵ ╰─╯ ╰─╯";
        assert_eq!(
            detach_epilogue(&tabs[..1], None, graticule::ColorStandard::Monochrome),
            logo
        );
        assert_eq!(
            detach_epilogue(&tabs, None, graticule::ColorStandard::Monochrome),
            format!("{logo}\n- 退出提示\n  nuo -t abc-123\n- Review changes\n  nuo -t def-456")
        );
    }

    #[test]
    fn detach_preserves_remote_endpoint_and_quotes_shell_arguments() {
        use crate::shell::surfaces::ClientTab;
        let tabs = [ClientTab::thread("a$b", None::<String>)];
        let output = detach_epilogue(
            &tabs,
            Some("wss://example.org/ws"),
            graticule::ColorStandard::Monochrome,
        );
        assert!(output.ends_with("\n- thread\n  nuo --remote wss://example.org/ws -t 'a$b'"));
    }

    #[test]
    fn epilogue_logo_applies_nuo_mineral_palette_per_color_standard() {
        let plain = epilogue_logo(graticule::ColorStandard::Monochrome);
        assert_eq!(plain, "╭─╮ ╷ ╷ ╭─╮\n╵ ╵ ╰─╯ ╰─╯");
        assert!(!plain.contains('\x1b'));

        let direct = epilogue_logo(graticule::ColorStandard::DirectColor);
        assert!(direct.contains("\x1b[38;2;196;92;76m╭─╮\x1b[0m"));
        assert!(direct.contains("\x1b[38;2;181;149;93m╷ ╷\x1b[0m"));
        assert!(direct.contains("\x1b[38;2;106;153;120m╭─╮\x1b[0m"));

        let indexed = epilogue_logo(graticule::ColorStandard::Indexed256);
        assert!(indexed.contains("\x1b[38;5;167m"));
        assert!(indexed.contains("\x1b[38;5;179m"));
        assert!(indexed.contains("\x1b[38;5;108m"));

        let ansi16 = epilogue_logo(graticule::ColorStandard::Ansi16);
        assert!(ansi16.contains("\x1b[31m"));
        assert!(ansi16.contains("\x1b[33m"));
        assert!(ansi16.contains("\x1b[32m"));
    }

    #[test]
    fn relink_backoff_separates_local_and_remote_policies() {
        // Local daemon restarts: immediate attempt 1, short 50..500ms cap, 10 attempts.
        assert_eq!(relink_delay_ms(false, 0, |_| 0), None);
        assert_eq!(relink_delay_ms(false, 1, |_| 0), Some(0));
        assert_eq!(relink_delay_ms(false, 2, |_| 0), Some(100));
        assert_eq!(relink_delay_ms(false, 10, |_| 0), Some(500));
        assert_eq!(relink_delay_ms(false, 11, |_| 0), None);

        // Remote WebSocket links: 20 exponential-backoff attempts with equal jitter in [base/2, base].
        assert_eq!(relink_delay_ms(true, 0, |_| 0), None);
        // Attempt 1 -> base 500ms -> equal jitter [250, 500].
        assert_eq!(relink_delay_ms(true, 1, |_| 0), Some(250));
        assert_eq!(relink_delay_ms(true, 1, |span| span), Some(500));
        // Attempt 4 -> 500ms * 2^3 = 4000ms -> [2000, 4000].
        assert_eq!(relink_delay_ms(true, 4, |_| 0), Some(2_000));
        assert_eq!(relink_delay_ms(true, 4, |span| span), Some(4_000));
        // Attempt 6+ -> capped at 10000ms -> [5000, 10000].
        assert_eq!(relink_delay_ms(true, 6, |_| 0), Some(5_000));
        assert_eq!(relink_delay_ms(true, 6, |span| span), Some(10_000));
        assert!(relink_delay_ms(true, REMOTE_RELINK_MAX_ATTEMPTS, |_| 0).is_some());
        assert_eq!(
            relink_delay_ms(true, REMOTE_RELINK_MAX_ATTEMPTS + 1, |_| 0),
            None
        );
    }

    #[test]
    fn a_restored_desk_mounts_the_focus_through_the_initial_subscribe() {
        // The focused thread must not also be pre-mounted: the initial subscribe
        // is what carries its readiness handshake, and a duplicate tab would be
        // reconciled twice (`[INV-CONT-05]`).
        let open = vec!["th_1".to_string(), "th_2".to_string(), "th_3".to_string()];
        assert_eq!(
            split_extra_tabs(&open, Some("th_2")),
            vec!["th_1".to_string(), "th_3".to_string()]
        );
        assert_eq!(split_extra_tabs(&open, None), open);
    }

    #[test]
    fn cold_start_never_restores_tabs_without_a_handoff_ticket() {
        let plan = RestorePlan::from_handoff(None);
        assert!(plan.focus_thread().is_none());
        assert!(plan.extra_tabs.is_empty());
    }

    #[test]
    fn a_handoff_ticket_restores_its_own_tabs_and_focus() {
        use crate::continuity::handoff::Handoff;

        let ticket = Handoff::new(vec!["th_a".into(), "th_b".into()], Some("th_b".into()));
        let restarted = RestorePlan::from_handoff(Some(ticket));
        assert_eq!(restarted.active.as_deref(), Some("th_b"));
        assert_eq!(restarted.extra_tabs, vec!["th_a".to_string()]);
    }

    #[test]
    fn handoff_focus_outranks_replayed_explicit_launch_flags() {
        let opts = client::ThreadInitOptions::default();
        assert_eq!(
            resolve_initial_target(
                Some("th_current"),
                Some("th_original".into()),
                false,
                false,
                &opts,
            ),
            nuo_protocol::ThreadTarget::Attach {
                id: Some("th_current".into()),
            }
        );
        assert_eq!(
            resolve_initial_target(Some("th_current"), None, true, false, &opts),
            nuo_protocol::ThreadTarget::Attach {
                id: Some("th_current".into()),
            }
        );
        assert_eq!(
            resolve_initial_target(None, None, false, false, &opts),
            nuo_protocol::ThreadTarget::New { options: None }
        );
    }

    #[test]
    fn remote_project_scope_preserves_explicit_override_and_never_uses_local_cwd() {
        let local_cwd = Some(PathBuf::from("/Users/alice/laptop"));
        let explicit = Some(PathBuf::from("/srv/remote/repo"));
        let relative = Some(PathBuf::from("sub/pkg"));

        // Local: explicit absolute wins, relative resolves against local cwd,
        // and omitted falls back to local cwd.
        assert_eq!(
            resolve_project_scope(false, explicit.clone(), local_cwd.clone()),
            explicit
        );
        assert_eq!(
            resolve_project_scope(false, relative.clone(), local_cwd.clone()),
            Some(PathBuf::from("/Users/alice/laptop/sub/pkg"))
        );
        assert_eq!(
            resolve_project_scope(false, None, local_cwd.clone()),
            local_cwd
        );

        // Remote: explicit override is preserved verbatim (never anchored to
        // local cwd); missing override stays None.
        assert_eq!(
            resolve_project_scope(true, explicit.clone(), local_cwd.clone()),
            explicit
        );
        assert_eq!(
            resolve_project_scope(true, relative.clone(), local_cwd.clone()),
            relative
        );
        assert_eq!(resolve_project_scope(true, None, local_cwd), None);
    }

    #[test]
    fn bare_remote_launch_lands_on_dashboard_while_explicit_targets_do_not() {
        use crate::shell::StartupOverlay;
        let remote_repo = PathBuf::from("/srv/remote/repo");

        // Bare remote launch: no thread, no --new, no --project, no prompt, no restored desk.
        assert!(should_land_on_remote_dashboard(
            true,
            &StartupOverlay::None,
            None,
            false,
            None,
            None,
            None,
        ));
        // Local bare launch never forces Dashboard.
        assert!(!should_land_on_remote_dashboard(
            false,
            &StartupOverlay::None,
            None,
            false,
            None,
            None,
            None,
        ));
        // Explicit remote --project goes straight to that workspace.
        assert!(!should_land_on_remote_dashboard(
            true,
            &StartupOverlay::None,
            None,
            false,
            Some(&remote_repo),
            None,
            None,
        ));
        // Explicit --new creates an unbound remote thread.
        assert!(!should_land_on_remote_dashboard(
            true,
            &StartupOverlay::None,
            None,
            true,
            None,
            None,
            None,
        ));
        // Explicit initial prompt opens a thread instead of hiding behind Dashboard.
        assert!(!should_land_on_remote_dashboard(
            true,
            &StartupOverlay::None,
            None,
            false,
            None,
            Some("check status"),
            None,
        ));
        // Explicit -t <id> or restored desk attaches directly.
        assert!(!should_land_on_remote_dashboard(
            true,
            &StartupOverlay::None,
            Some("th_1"),
            false,
            None,
            None,
            None,
        ));
        assert!(!should_land_on_remote_dashboard(
            true,
            &StartupOverlay::None,
            None,
            false,
            None,
            None,
            Some("th_restored"),
        ));
    }

    #[test]
    fn bare_launch_starts_on_blank_tab_while_explicit_targets_do_not() {
        use crate::shell::StartupOverlay;

        // Bare `nuo` launch opens a Blank Tab without creating a server thread.
        assert!(should_start_on_blank_tab(
            &StartupOverlay::None,
            None,
            false,
            false,
            None,
            None,
        ));
        // Explicit `-t <id>` attaches directly.
        assert!(!should_start_on_blank_tab(
            &StartupOverlay::None,
            Some("th_1"),
            false,
            false,
            None,
            None,
        ));
        // Explicit `--new` opens a fresh thread directly.
        assert!(!should_start_on_blank_tab(
            &StartupOverlay::None,
            None,
            true,
            false,
            None,
            None,
        ));
        // Explicit `--resume` resumes directly.
        assert!(!should_start_on_blank_tab(
            &StartupOverlay::None,
            None,
            false,
            true,
            None,
            None,
        ));
        // Explicit initial prompt starts a thread directly.
        assert!(!should_start_on_blank_tab(
            &StartupOverlay::None,
            None,
            false,
            false,
            Some("hello"),
            None,
        ));
        // `/restart` handoff restores the previous desk directly.
        assert!(!should_start_on_blank_tab(
            &StartupOverlay::None,
            None,
            false,
            false,
            None,
            Some("th_restored"),
        ));
        // Explicit startup overlays (Dashboard, Settings, SessionsPicker) go straight there.
        assert!(!should_start_on_blank_tab(
            &StartupOverlay::Dashboard,
            None,
            false,
            false,
            None,
            None,
        ));
        assert!(!should_start_on_blank_tab(
            &StartupOverlay::Settings { category: None },
            None,
            false,
            false,
            None,
            None,
        ));
        assert!(!should_start_on_blank_tab(
            &StartupOverlay::SessionsPicker,
            None,
            false,
            false,
            None,
            None,
        ));
    }
}

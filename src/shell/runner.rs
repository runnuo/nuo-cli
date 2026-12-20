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
            run_dashboard(project_override, unattended_at_start, confined_at_start).await
        }
        TuiMode::Settings { category } => {
            let cat_str = category.or_else(|| {
                std::env::var("NUO_SETTINGS_NAV")
                    .or_else(|_| std::env::var("NUO_SETTINGS_CATEGORY"))
                    .ok()
            });
            let cat = cat_str
                .as_deref()
                .filter(|s| !s.is_empty())
                .and_then(nuo_view::views::ConfigCategory::from_name)
                .map(|c| c as usize);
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
            // `[INV-CONT-07]`: bare `nuo` restores the desk it left. A
            // blank thread is an explicit request — `--new` / `-n`, or a prompt
            // that has nowhere to go but a fresh thread.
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
        None,
        None,
        None,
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

fn print_detach_epilogue(target_server: &client::ClientTarget) {
    match target_server {
        client::ClientTarget::Local(info) => {
            let endpoint = info
                .local_endpoint
                .clone()
                .map(|endpoint| endpoint.to_string())
                .unwrap_or_else(|| format!("port {}", info.port));
            eprintln!(
                "nuo: detached from hosted server (PID {}, {}).\n  • Reconnect:   nuo\n  • Terminate:   nuo-server service stop",
                info.pid, endpoint
            );
        }
        client::ClientTarget::Remote(rem) => {
            eprintln!(
                "nuo: detached from remote server ({}).\n  • Reconnect:   nuo --remote {} --token <token>",
                rem.endpoint_display(),
                rem.endpoint_display()
            );
        }
    }
}

/// The desk a cold start should restore.
///
/// Three shapes, each carrying its own [`BenchSession`]:
///
/// - [`Self::mounting`] — the primary window's own tab set, re-mounted with one
///   thread focused first;
/// - [`Self::bare`] — a launch that resolves its own thread (an explicit attach,
///   `--new`, the picker): nothing is re-mounted, but the window still
///   [occupies](crate::shell::bench_session::BenchSession::occupy) the desk;
/// - [`Self::none`] — a panel (dashboard, settings): no restore and no claim.
///
/// The `bench` session is what carries the lease, so a plan must stay alive for
/// as long as the window it describes (`[INV-CONT-04]`).
#[derive(Debug)]
pub(crate) struct RestorePlan {
    /// Threads to re-mount, in tab order, excluding the focused one (which the
    /// initial subscribe mounts).
    pub extra_tabs: Vec<String>,
    /// The thread to subscribe first.
    pub active: Option<String>,
    /// This window's relationship to the desk: what it owns, and what it may
    /// write.
    pub bench: crate::shell::bench_session::BenchSession,
}

impl RestorePlan {
    /// A launch with no desk **and no claim on one**: the dashboard and the
    /// settings view are panels, not desks, so they neither restore a tab set
    /// nor take the entry's lease. Holding the lease from a monitor pane would
    /// make the user's real window open clean for no reason.
    fn none() -> Self {
        Self::bare(crate::shell::bench_session::BenchSession::detached())
    }

    /// A launch that resolves its own thread: nothing is re-mounted and nothing
    /// is restored. The `bench` session still decides *ownership* of the desk
    /// (`[INV-CONT-04]`), which is why it is carried rather than dropped.
    fn bare(bench: crate::shell::bench_session::BenchSession) -> Self {
        Self {
            extra_tabs: Vec::new(),
            active: None,
            bench,
        }
    }

    fn focus_thread(&self) -> Option<&str> {
        self.active.as_deref()
    }

    /// A restore that mounts `open` with `active` focused first
    /// (`[INV-CONT-05]`).
    fn mounting(
        open: &[String],
        active: Option<String>,
        bench: crate::shell::bench_session::BenchSession,
    ) -> Self {
        Self {
            extra_tabs: split_extra_tabs(open, active.as_deref()),
            active,
            bench,
        }
    }
}

/// Derive the desk a launch belongs to (`[INV-CONT-02]`).
///
/// Pure: only the launch arguments and the working directory are consulted, in
/// the fixed precedence `Remote > unbound Role > Project`.
fn resolve_entry(
    remote: Option<&str>,
    role: Option<&str>,
    project_scope: Option<&std::path::Path>,
) -> crate::continuity::EntryKey {
    use crate::continuity::{EntryKey, LaunchContext};

    match (remote, role) {
        (Some(endpoint), _) => EntryKey::derive(LaunchContext::Remote(endpoint)),
        (None, Some(role)) if EntryKey::is_unbound_role(role) => {
            EntryKey::derive(LaunchContext::UnboundRole(role))
        }
        (None, _) => {
            let dir = project_scope
                .map(std::path::Path::to_path_buf)
                .or_else(|| std::env::current_dir().ok())
                .unwrap_or_else(|| std::path::PathBuf::from("."));
            EntryKey::derive(LaunchContext::Project(&dir))
        }
    }
}

/// Claim `entry`'s desk for a window that resolves its own thread.
///
/// An explicit launch (`--new`, `-t <id>`, the picker) neither restores nor
/// rewrites the desk, but it still occupies it (`[INV-CONT-04]`): a live window
/// that left the lease free would let the next bare `nuo` load a stale tab set
/// and re-attach threads this one already has open.
fn plan_occupy(entry: crate::continuity::EntryKey) -> crate::shell::bench_session::BenchSession {
    let outcome = crate::continuity::lease::acquire(&entry);
    crate::shell::bench_session::BenchSession::occupy(entry, outcome)
}

/// Resolve the desk a cold start should restore.
///
/// Precedence (`[INV-CONT-02]`, `[INV-HANDOFF-04]`):
///
/// 1. a one-shot `Handoff` ticket, which restores *this* window exactly;
/// 2. otherwise the `Bench` behind `entry`, but only when this window wins the
///    lease — a second window in the same project opens clean rather than
///    cloning the primary's tabs.
///
/// Both dependencies that used to be read from global state inside this
/// function — the consumed ticket and the bench store — are parameters, so the
/// whole ladder is exercisable without touching the user's state directory or
/// the process environment.
fn plan_restore(
    entry: crate::continuity::EntryKey,
    store: &crate::continuity::BenchStore,
    ticket: Option<crate::continuity::handoff::Handoff>,
) -> RestorePlan {
    // The desk this window will write is the *ticket's* entry, which can differ
    // from the derived one (a secondary window restarting onto another
    // project's desk). Claim exactly one desk, and claim the one we will use:
    // acquiring the derived entry too would take a lock this window never
    // needs, and holding it would block that desk's real window.
    let target = ticket
        .as_ref()
        .and_then(crate::continuity::handoff::Handoff::entry)
        .unwrap_or_else(|| entry.clone());
    // The lease is moved into the returned `BenchSession`, so it stays held for
    // as long as this window lives (`[INV-CONT-04]`). Dropping it here — as the
    // borrowed-outcome form of `attach` used to — released the desk the instant
    // the plan was built, which is why every later window restored and
    // re-attached the desk the live window was still working in.
    let outcome = crate::continuity::lease::acquire(&target);

    // 1. A hot-restart ticket wins outright: it names this very window.
    if let Some(ticket) = ticket {
        // `attach` consumes the outcome: a primary window keeps the lease, a
        // secondary window gets an inert session (no store, no writes) but
        // still restores the ticket's tabs, because its desk is its own view.
        let mut bench = crate::shell::bench_session::BenchSession::attach(target, outcome);
        bench.adopt(ticket.open_threads.clone(), ticket.active_thread.clone());
        let active = ticket
            .active_thread
            .clone()
            .or_else(|| ticket.open_threads.first().cloned());
        return RestorePlan::mounting(&ticket.open_threads, active, bench);
    }

    let bench_session = crate::shell::bench_session::BenchSession::attach(target, outcome);

    // 2. A secondary window opens clean: the primary owns the desk, and
    //    cloning its tabs would give two identical desks fighting over focus.
    if !bench_session.is_primary() {
        return RestorePlan::bare(bench_session);
    }

    // 3. The primary window restores its own desk, when there is one.
    let Some(bench) = store.load(&entry) else {
        return RestorePlan::bare(bench_session);
    };
    if bench.is_empty() {
        return RestorePlan::bare(bench_session);
    }
    let mut bench_session = bench_session;
    bench_session.adopt(bench.open_threads.clone(), bench.active_thread.clone());
    let active = bench
        .active_thread
        .clone()
        .or_else(|| bench.open_threads.first().cloned());
    RestorePlan::mounting(&bench.open_threads, active, bench_session)
}

/// Whether a launch is a **panel** — a view over the server with no thread tab
/// set of its own — rather than a desk.
///
/// Panels are deliberately excluded from desk ownership: `nuo dashboard` in a
/// spare pane must never decide what the project's real window restores.
fn launches_panel(overlay: &crate::shell::StartupOverlay) -> bool {
    matches!(
        overlay,
        crate::shell::StartupOverlay::Dashboard | crate::shell::StartupOverlay::Settings { .. }
    )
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
#[allow(clippy::too_many_arguments)]
pub async fn run_attached(
    session_id: Option<String>,
    fresh: bool,
    project_override: Option<PathBuf>,
    unattended_at_start: bool,
    confined_at_start: bool,
    role: Option<String>,
    resume: bool,
    initial_overlay: crate::shell::StartupOverlay,
    initial_prompt: Option<String>,
    explicit_port: Option<u16>,
    remote: Option<String>,
    token: Option<String>,
) -> Result<(), Box<dyn std::error::Error>> {
    let init_options = client::ThreadInitOptions::new(unattended_at_start, confined_at_start)
        .with_role(role.clone())
        .with_resume(resume);
    let is_remote = remote.is_some();
    let project_scope = if is_remote {
        None
    } else {
        project_override
            .clone()
            .or_else(|| std::env::current_dir().ok())
    };
    let dashboard_only_launch = matches!(initial_overlay, crate::shell::StartupOverlay::Dashboard)
        && session_id.is_none()
        && !fresh;
    // `nuo attach` with no id asks for the picker; that is an explicit target,
    // never a desk restore.
    let wants_picker = matches!(
        initial_overlay,
        crate::shell::StartupOverlay::SessionsPicker
    );

    let explicit_target = wants_picker || session_id.is_some() || fresh;
    // A panel is not a desk: the dashboard and the settings view are views over
    // the server, not a tab set of their own, so they neither restore a desk nor
    // claim one. A monitor pane that took the lease would make the user's real
    // window in the same project open clean for no reason.
    let panel_only = launches_panel(&initial_overlay);

    // `[INV-CONT-07]` / `[INV-HANDOFF-04]`: the ticket is
    // consumed unconditionally on every interactive launch, before anything
    // decides which door this window came through. A `/restart` replays the
    // launch flags (`-t <id>`, `--new`, `--role`, …), so a window restarted from
    // an explicit target arrives with *both* a ticket and an explicit request —
    // and the ticket is the authoritative record of what that window had open.
    // Leaving it unconsumed would leak `NUO_HANDOFF_FILE` into child processes
    // and lose every tab except the replayed one.
    crate::continuity::handoff::sweep_stale(
        &nuo_host::paths::for_app(nuo_host::paths::CLI_APP_NAME).handoffs_dir(),
    );
    let ticket = crate::continuity::handoff::take_from_env();
    let entry = resolve_entry(remote.as_deref(), role.as_deref(), project_scope.as_deref());
    let bench_store = crate::continuity::BenchStore::default();

    // The launch decision, in precedence order (`[INV-CONT-02]`):
    let restore = match (ticket, panel_only, explicit_target) {
        // 1. A one-shot ticket names this very window: restore exactly it.
        (Some(ticket), _, _) => plan_restore(entry, &bench_store, Some(ticket)),
        // 2. A panel is not a desk: neither restore nor claim one.
        (None, true, _) => RestorePlan::none(),
        // 3. An explicit target restores nothing, but it still occupies the
        //    desk (`[INV-CONT-04]`): a live window that held no lease would let
        //    the next bare `nuo` resurrect a stale tab set on top of it.
        (None, false, true) => RestorePlan::bare(plan_occupy(entry)),
        // 4. Anything else is a cold start: restore the desk this entry left.
        (None, false, false) => plan_restore(entry, &bench_store, None),
    };

    let initial_subscribe = if dashboard_only_launch {
        None
    } else {
        let target = match session_id {
            Some(id) => nuo_protocol::ThreadTarget::Attach { id: Some(id) },
            None if fresh => nuo_protocol::ThreadTarget::New {
                options: (!init_options.is_default()).then_some(init_options.clone()),
            },
            None if wants_picker => nuo_protocol::ThreadTarget::Picker {
                options: Some(init_options.clone()),
            },
            None => match restore.focus_thread() {
                // The restored desk names a thread: subscribe it first, and let
                // the declarative reconciliation hydrate the rest
                // (`[INV-CONT-05]`).
                Some(id) => nuo_protocol::ThreadTarget::Attach {
                    id: Some(id.to_string()),
                },
                // No desk: a blank thread, exactly as `nuo --new` would.
                None => nuo_protocol::ThreadTarget::New {
                    options: (!init_options.is_default()).then_some(init_options.clone()),
                },
            },
        };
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

    // Capture the desk before the outcome is consumed by the history flush:
    // a restart must not depend on whether the link was still up at exit.
    let restart = outcome.restart_requested;
    let restart_signature = tabs_signature(&outcome);
    let restart_entry = outcome.bench_entry.clone();

    if !outcome.active_session_id.is_empty()
        && let Some(exit_tx) = outcome.exit_tx
        && let Err(error) = exit_tx.try_send(client::ClientOutbound::Request {
            thread_id: Some(outcome.active_session_id),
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
    // terminal is restored, the desk flushed, and the drafts sealed. Replacing
    // the image any earlier would leave the successor re-entering raw mode over
    // a half-restored screen.
    if restart {
        return restart_in_place(restart_entry, restart_signature);
    }

    if let Some(target_server) = resolved_target {
        print_detach_epilogue(&target_server);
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
    entry: Option<crate::continuity::EntryKey>,
    (open_threads, active_thread): (Vec<String>, Option<String>),
) -> Result<(), Box<dyn std::error::Error>> {
    use crate::continuity::{EntryKey, handoff};

    let entry = entry
        .or_else(|| {
            std::env::current_dir()
                .ok()
                .map(|dir| EntryKey::derive(crate::continuity::LaunchContext::Project(&dir)))
        })
        .ok_or("cannot restart in place: this window has no entry key")?;

    let ticket = handoff::Handoff::new(&entry, open_threads, active_thread).with_launch_args(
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
    fn an_explicit_launch_never_restores_a_desk() {
        let plan = RestorePlan::none();
        assert!(plan.focus_thread().is_none());
        assert!(plan.extra_tabs.is_empty());
    }

    /// The reported defect, at the planning layer: a second window in one
    /// project must not re-attach the desk the first window is still working in
    /// (`[INV-CONT-04]`).
    #[test]
    fn a_second_window_opens_clean_while_the_first_holds_the_desk() {
        use crate::continuity::{BenchStore, EntryKey};

        let dir = tempfile::tempdir().unwrap();
        let store = BenchStore::new(dir.path().to_path_buf());
        let entry = EntryKey::Project {
            bucket: "runner-desk-occupied".into(),
        };
        store
            .record(
                &entry,
                vec!["th_1".into(), "th_2".into()],
                Some("th_2".into()),
            )
            .unwrap();

        // The first window wins the free desk and mounts its tab set.
        let first = plan_restore(entry.clone(), &store, None);
        assert_eq!(first.active.as_deref(), Some("th_2"));
        assert_eq!(first.extra_tabs, vec!["th_1".to_string()]);
        assert!(first.bench.is_primary(), "the first window owns the desk");

        // A second window, launched while the first is alive, must open clean.
        let second = plan_restore(entry.clone(), &store, None);
        assert_eq!(
            second.active, None,
            "a live primary keeps the desk: the next window must not re-attach \
             the thread it is working in"
        );
        assert!(second.extra_tabs.is_empty());
        assert!(!second.bench.is_primary());

        // Once the first window is gone, the desk is restorable again.
        drop(first);
        drop(second);
        let third = plan_restore(entry, &store, None);
        assert_eq!(third.active.as_deref(), Some("th_2"));
        assert!(third.bench.is_primary());
    }

    /// A hot-restart ticket restores this window even when another window owns
    /// the derived entry's desk, and stays read-only in that case
    /// (`[INV-HANDOFF-04]`, `[INV-CONT-06]`).
    #[test]
    fn a_handoff_ticket_restores_its_own_tabs_even_beside_a_live_window() {
        use crate::continuity::{BenchStore, EntryKey, handoff::Handoff};

        let dir = tempfile::tempdir().unwrap();
        let store = BenchStore::new(dir.path().to_path_buf());
        let entry = EntryKey::Project {
            bucket: "runner-desk-handoff".into(),
        };
        store
            .record(&entry, vec!["other".into()], Some("other".into()))
            .unwrap();
        let live = plan_restore(entry.clone(), &store, None);
        assert!(live.bench.is_primary());

        let ticket = Handoff::new(
            &entry,
            vec!["th_a".into(), "th_b".into()],
            Some("th_b".into()),
        );
        let restarted = plan_restore(entry, &store, Some(ticket));
        assert_eq!(
            restarted.active.as_deref(),
            Some("th_b"),
            "the ticket names this very window, so it wins over desk arbitration"
        );
        assert_eq!(restarted.extra_tabs, vec!["th_a".to_string()]);
        assert!(
            !restarted.bench.is_primary(),
            "restoring read-only beside a live owner must not write the desk"
        );
    }

    #[test]
    fn a_panel_launch_is_never_a_desk() {
        use crate::shell::StartupOverlay;

        assert!(launches_panel(&StartupOverlay::Dashboard));
        assert!(launches_panel(&StartupOverlay::Settings { category: None }));
        assert!(!launches_panel(&StartupOverlay::None));
        assert!(!launches_panel(&StartupOverlay::SessionsPicker));
    }
}

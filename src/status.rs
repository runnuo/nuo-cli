//! `nuo status`: the first control-plane client of the server
//! monitor protocol. One-shot by default (`nuo status`), a live table with
//! `--watch`, machine-readable frames with `--json`.
//!
//! Status never spawns a server: observing is only
//! meaningful when a host is already running, so a missing/stale discovery
//! record is a clean "no server" report, not an excuse to start one.
//!
//! This module is presentation only: the monitor-protocol client and stream
//! folding live in the CLI transport; what remains here is terminal rendering.

use jiff::tz::TimeZone;
use nuo::monitor_rows::{upsert_session_row, upsert_task_row};
use nuo::transport::{self as client, ServerDiagnostics};
use nuo_protocol::{
    MonitorAction, MonitorEvent, MonitorSnapshot, MonitoredThread, ThreadActivity, ThreadHosting,
};

/// How `nuo status` renders its stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatusOptions {
    pub watch: bool,
    pub json: bool,
    pub include_idle: bool,
    pub diagnostic: bool,
}

pub async fn run(
    remote: Option<client::RemoteServer>,
    opts: StatusOptions,
) -> Result<(), Box<dyn std::error::Error>> {
    if opts.diagnostic {
        let diag = client::diagnose_server(nuo::dev_env::current().diagnostic_label()).await;
        render_diagnostics(&diag, opts.json);
        if opts.watch {
            return Err("cannot watch static diagnostic output".into());
        }
        if opts.json || !diag.discovery_valid {
            return Ok(());
        }
        println!();
    }

    let target = if let Some(remote) = remote {
        client::ClientTarget::Remote(remote)
    } else {
        let Some(info) = client::discover().await else {
            let diag = client::diagnose_server(nuo::dev_env::current().diagnostic_label()).await;
            render_diagnostics(&diag, opts.json);
            return Ok(());
        };
        if let Err(error) = info.check_protocol() {
            if opts.diagnostic {
                return Ok(());
            }
            return Err(error.into());
        }
        client::ClientTarget::Local(info)
    };
    let action = MonitorAction {
        watch: opts.watch,
        include_idle: opts.include_idle,
    };
    let mut link = target
        .connect_server(Some(action))
        .await
        .map_err(|error| match target {
            client::ClientTarget::Remote(_) => {
                "remote status handshake failed; check address, TLS, credentials and protocol"
                    .to_owned()
            }
            _ => error.to_string(),
        })?;
    if !nuo_protocol::protocol_accepts(link.hello.protocol) {
        return Err("incompatible server protocol".into());
    }
    if link.hello.monitor.is_none() {
        return Err("server omitted requested monitor snapshot".into());
    }
    let info = StatusServer::new(&target, &link.hello);
    let rx = &mut link.monitor_rx;
    // The first frame is always the snapshot; from then on the stream is
    // maintained client-side by folding diffs, so `--watch` renders one
    // coherent table instead of a raw event log.
    let mut state = match rx.recv().await {
        Some(MonitorEvent::Snapshot(snapshot)) => snapshot,
        Some(_) => return Err("monitor stream opened without a snapshot".into()),
        None => return Err("server closed the monitor stream".into()),
    };
    render(&info, &state, opts);
    if !opts.watch {
        return Ok(());
    }
    while let Some(event) = rx.recv().await {
        match event {
            MonitorEvent::Snapshot(snapshot) => state = snapshot,
            MonitorEvent::ThreadAdded(row) | MonitorEvent::ThreadUpdated(row) => {
                upsert_session_row(&mut state.threads, row);
            }
            MonitorEvent::ThreadRemoved { thread_id } => {
                state.threads.retain(|row| row.id != thread_id);
            }
            MonitorEvent::TaskUpdated(task) => {
                upsert_task_row(&mut state.tasks, task);
            }
            MonitorEvent::TaskRemoved { task_id } => {
                state.tasks.retain(|row| row.id != task_id);
            }
            MonitorEvent::PersistenceHealth { health } => {
                state.persistence_health = Some(health);
            }
            MonitorEvent::ServerPhaseChanged(phase) => {
                let is_draining = matches!(phase, nuo_protocol::ServerPhase::Draining { .. });
                let failed_msg = match &phase {
                    nuo_protocol::ServerPhase::Failed { message, .. } => Some(message.clone()),
                    _ => None,
                };
                state.server_phase = phase;
                if is_draining {
                    if !opts.json {
                        eprintln!("nuo: server is shutting down; watch ended.");
                    } else {
                        render(&info, &state, opts);
                    }
                    return Ok(());
                }
                if let Some(message) = failed_msg {
                    if !opts.json {
                        eprintln!("nuo: server startup failed: {message}; watch ended.");
                    } else {
                        render(&info, &state, opts);
                    }
                    return Ok(());
                }
            }
        }
        render(&info, &state, opts);
    }
    if let Ok(Some(loss)) = link.closed_rx.await {
        return Err(loss.detail().to_string().into());
    }
    Ok(())
}

pub fn render_diagnostics(diag: &ServerDiagnostics, json: bool) {
    if json {
        println!(
            "{}",
            serde_json::to_string(diag).unwrap_or_else(|_| "{}".to_string())
        );
    } else {
        print!("{}", format_diagnostics(diag));
    }
}

/// The human-readable server diagnostics output.
pub(crate) fn format_diagnostics(diag: &ServerDiagnostics) -> String {
    // The command's single environment read: this process paints
    // clocks for one operator, so it resolves its zone once, here.
    let time_format = TimeZone::system();
    format_diagnostics_with(diag, &time_format)
}

fn format_diagnostics_with(diag: &ServerDiagnostics, time_format: &TimeZone) -> String {
    let mut out = String::new();
    out.push_str("nuo status — system status & diagnostics:\n");

    // Instance scope first: every path below reads differently
    // once the reader knows whether this client resolves the host instance
    // or an isolated dev / `NUO_HOME` sandbox ( `[INV-DEV-04]`).
    if !diag.sandbox.is_empty() {
        out.push_str(&format!("  Sandbox:           {}\n", diag.sandbox));
    }
    out.push_str(&format!(
        "  Instance:          {} (default port {})\n",
        diag.instance_dir.display(),
        diag.default_port
    ));

    // Discovery record
    out.push_str("  Discovery Record: ");
    match &diag.discovery_record {
        Some(rec) => {
            let ver = rec.version.as_str();
            let alive_tag = if client::is_process_alive(rec.pid) {
                "alive"
            } else {
                "dead/stale"
            };
            out.push_str(&format!(
                "present (PID {}, {}, v{}, port {})\n",
                rec.pid, alive_tag, ver, rec.port
            ));
            out.push_str(&format!("    • Path: {}\n", diag.discovery_path.display()));
        }
        None => {
            out.push_str(&format!("missing ({})\n", diag.discovery_path.display()));
        }
    }

    // Instance Lock
    out.push_str("  Instance Lock:    ");
    if diag.lock_held {
        if let Some(pid) = diag.lock_holder_pid {
            let alive_tag = if diag.lock_holder_alive {
                "alive"
            } else {
                "dead"
            };
            out.push_str(&format!("HELD by PID {pid} (process {alive_tag})\n"));
        } else {
            out.push_str("HELD by another process\n");
        }
        out.push_str(&format!("    • Path: {}\n", diag.lock_path.display()));
    } else {
        out.push_str(&format!("free ({})\n", diag.lock_path.display()));
    }

    // Endpoints
    out.push_str("  Control Endpoints:\n");
    if let Some(endpoint) = &diag.local_endpoint {
        let local_status = if diag.local_endpoint_connectable {
            "active (connectable)"
        } else if diag.local_endpoint_exists {
            "unresponsive"
        } else {
            "not created"
        };
        out.push_str(&format!("    • Local: {endpoint} ({local_status})\n"));
    } else {
        out.push_str("    • Local: unavailable (endpoint resolution failed)\n");
    }

    if diag.tcp_port == 0 && diag.discovery_valid {
        out.push_str("    • TCP: disabled (zero-attack-surface client-bound posture)\n");
    } else {
        let tcp_status = if diag.tcp_listening {
            "listening"
        } else {
            "closed"
        };
        out.push_str(&format!(
            "    • TCP: ws://127.0.0.1:{} ({tcp_status})\n",
            diag.tcp_port
        ));
    }

    // Startup Log
    if let Some(last_log) = &diag.last_startup_log {
        out.push_str("  Recent Startup Log:\n");
        for line in last_log.lines().take(5) {
            out.push_str(&format!("    | {line}\n"));
        }
    }

    // Recent Runtime Diagnostics
    if !diag.recent_events.is_empty() {
        out.push_str("  Recent Runtime Diagnostics:\n");
        for ev in &diag.recent_events {
            let time_str = format_timestamp_ms(ev.timestamp_ms, time_format);
            out.push_str(&format!(
                "    | [{time_str}] [{}:{}] {}: {}\n",
                ev.process_kind, ev.pid, ev.event_kind, ev.summary
            ));
        }
    }

    // High level diagnosis ( `[INV-SRVPHASE-08]`):
    // Reflect live `ServerPhase` and `PersistenceHealth` from the `Hello`
    // probe before claiming the server is healthy.
    out.push_str("  Diagnosis:        ");
    if let Some(nuo_protocol::ServerPhase::Failed { message, .. }) = &diag.live_phase {
        out.push_str(&format!("Server startup failed: {message}\n"));
    } else if let Some(nuo_protocol::ServerPhase::Draining { reason }) = &diag.live_phase {
        match reason.as_deref().filter(|r| !r.is_empty()) {
            Some(r) => out.push_str(&format!("Server is shutting down ({r}).\n")),
            None => out.push_str("Server is shutting down.\n"),
        }
    } else if let Some(phase @ nuo_protocol::ServerPhase::Initializing { .. }) = &diag.live_phase {
        let detail = client::format_init_phase(phase).unwrap_or_else(|| "initializing".into());
        out.push_str(&format!(
            "Server is initializing ({detail}). (Observe with `nuo status --watch`)\n"
        ));
    } else if let Some(health) = &diag.live_persistence_health
        && !health.is_healthy()
    {
        let detail = health.detail().unwrap_or("unknown error");
        out.push_str(&format!(
            "Server is running with degraded persistence: {detail}\n"
        ));
    } else if diag.live_probe_attempted && diag.live_phase.is_none() {
        out.push_str(
            "Server endpoint is open but did not answer Wire::Hello within 500 ms (unresponsive or wedged).\n",
        );
    } else if diag.discovery_valid && diag.tcp_listening {
        out.push_str("Server is running and healthy (hosted standalone posture). (Observe with `nuo status --watch`)\n");
    } else if diag.discovery_valid && diag.local_endpoint_connectable {
        out.push_str("Server is running and healthy (client-bound local IPC). (Observe with `nuo status --watch`)\n");
    } else if diag.lock_held && diag.discovery_record.is_none() {
        out.push_str(
            "Ghost server detected: Instance lock is held but discovery record is missing.\n",
        );
        out.push_str("                    Check the supervisor logs for startup errors.\n");
    } else if !diag.lock_held && diag.discovery_record.is_some() {
        out.push_str("Stale discovery record: Process is gone but discovery record remains.\n");
        out.push_str("                    Start a new server with `nuo-server run` or through your supervisor.\n");
    } else if !diag.lock_held {
        out.push_str("No session server is running.\n");
        out.push_str(
            "                    Start one with `nuo-server run` or through your supervisor.\n",
        );
    } else {
        out.push_str("Server state is transitioning or unresponsive.\n");
    }

    out
}

#[derive(serde::Serialize)]
struct StatusServer<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    pid: Option<u32>,
    port: u16,
    version: &'a str,
    protocol: u32,
    started_at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    local_endpoint: Option<&'a nuo_protocol::LocalEndpoint>,
    transport: &'static str,
    endpoint: String,
}
impl<'a> StatusServer<'a> {
    fn new(target: &'a client::ClientTarget, hello: &'a client::ServerHelloInfo) -> Self {
        let (pid, port, local_endpoint, transport, endpoint) = match target {
            client::ClientTarget::Local(i) => (
                Some(i.pid),
                i.port,
                i.local_endpoint.as_ref(),
                if i.port == 0 {
                    "local_ipc_zero_tcp"
                } else {
                    "local"
                },
                "local".to_string(),
            ),
            client::ClientTarget::Remote(r) => {
                (None, r.port, None, "websocket", r.endpoint_display())
            }
        };
        Self {
            pid,
            port,
            local_endpoint,
            transport,
            endpoint,
            version: &hello.version,
            protocol: hello.protocol,
            started_at: hello.started_at,
        }
    }
}

fn render(info: &StatusServer<'_>, snapshot: &MonitorSnapshot, opts: StatusOptions) {
    if opts.json {
        let payload = serde_json::json!({
            "server": info,
            "snapshot": snapshot,
        });
        println!(
            "{}",
            serde_json::to_string(&payload).unwrap_or_else(|_| "{}".to_string())
        );
        return;
    }
    if opts.watch {
        // Cheap in-place refresh: clear the screen and redraw. A full
        // alternate-screen TUI is overkill for a status table.
        print!("\x1b[2J\x1b[H");
    }

    let transport = &info.endpoint;
    let uptime = format_uptime(info.started_at);
    let root = if snapshot.project_root.is_empty() {
        "all projects"
    } else {
        snapshot.project_root.as_str()
    };

    let phase_badge = match &snapshot.server_phase {
        phase @ nuo_protocol::ServerPhase::Initializing { .. } => {
            let desc = client::format_init_phase(phase).unwrap_or_else(|| "initializing".into());
            format!("Initializing: {desc}")
        }
        nuo_protocol::ServerPhase::Ready => "Ready".to_string(),
        nuo_protocol::ServerPhase::Reloading => "Reloading".to_string(),
        nuo_protocol::ServerPhase::Draining { .. } => "Draining".to_string(),
        nuo_protocol::ServerPhase::Failed { message, .. } => {
            let detail = message.lines().next().unwrap_or("").trim();
            if detail.is_empty() {
                "Failed".to_string()
            } else {
                format!("Failed: {detail}")
            }
        }
    };
    println!(
        "● Nuo [{phase_badge}] | Server {} (uptime {})",
        info.pid
            .map_or_else(|| snapshot.server_id.clone(), |pid| format!("PID {pid}")),
        uptime
    );
    println!("  Transport: {transport} | Project: {root}");

    let db_path = nuo_host::paths::get().db_file();
    let db_status = format_db_status(snapshot);
    println!("  Database:  {} ({})", db_path.display(), db_status);
    if let Some(record) = nuo_host::update::check::load(
        &nuo_host::paths::for_app(nuo_host::paths::CLI_APP_NAME).update_check_file(),
    ) && record.is_older_than_latest(info.version)
    {
        let proto_note = if record.protocol_changed(info.protocol) {
            format!("; Wire {} -> {}", info.protocol, record.protocol)
        } else {
            String::new()
        };
        println!(
            "  Update:    nuo-server {} available (connected: {}{}; run `nuo-server update` on host)",
            record.latest, info.version, proto_note
        );
    }
    println!();

    println!("{}", table(snapshot));
}

pub(crate) fn format_db_status(snapshot: &MonitorSnapshot) -> String {
    match (
        &snapshot.server_phase,
        &snapshot.persistence_health,
        snapshot.storage,
    ) {
        (
            nuo_protocol::ServerPhase::Initializing {
                stage: nuo_protocol::ServerInitStage::Storage,
                ..
            },
            _,
            _,
        ) => "initializing…".to_string(),
        (nuo_protocol::ServerPhase::Failed { .. }, _, _) => "unavailable".to_string(),
        (_, Some(health), _) if !health.is_healthy() => {
            format!("Degraded: {}", health.detail().unwrap_or_default())
        }
        (_, _, Some(storage)) if storage.is_elevated() => {
            // A healthy writer with an unreclaimable WAL: the writer is fine,
            // the *storage* is not, and the cause is a reader holding a
            // snapshot older than the checkpoint can pass.
            let oldest = storage
                .oldest_reader_ms
                .map(|age| format!(", oldest reader {age} ms"))
                .unwrap_or_default();
            format!(
                "WAL {} KiB, {}/{} readers{oldest}",
                storage.wal_bytes / 1024,
                storage.active_readers,
                storage.reader_capacity
            )
        }
        _ => "WAL healthy".to_string(),
    }
}

/// Resolve the zone once per command. Headless diagnostics include seconds.
fn format_timestamp_ms(timestamp_ms: u64, zone: &TimeZone) -> String {
    i64::try_from(timestamp_ms)
        .ok()
        .and_then(|ms| jiff::Timestamp::from_millisecond(ms).ok())
        .map(|ts| {
            ts.to_zoned_datetime(zone.clone())
                .strftime("%Y-%m-%d %H:%M:%S")
                .to_string()
        })
        .unwrap_or_else(|| "unknown time".to_string())
}

fn format_uptime(started_at_secs: u64) -> String {
    if started_at_secs == 0 {
        return "–".to_string();
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if now < started_at_secs {
        return "just started".to_string();
    }
    let elapsed = now - started_at_secs;
    if elapsed < 60 {
        format!("{elapsed}s")
    } else if elapsed < 3600 {
        format!("{}m {}s", elapsed / 60, elapsed % 60)
    } else {
        format!("{}h {}m", elapsed / 3600, (elapsed % 3600) / 60)
    }
}

/// The human-readable table. Extracted (and `pub(crate)`) so tests can pin
/// the layout without a server.
pub(crate) fn table(snapshot: &MonitorSnapshot) -> String {
    let mut out = String::new();
    let root = if snapshot.project_root.is_empty() {
        "all projects"
    } else {
        snapshot.project_root.as_str()
    };
    out.push_str(&format!(
        "nuo status — {} — {} thread(s) needing attention\n",
        root,
        snapshot.threads.len()
    ));
    // Storage pressure is a separate question from writer health: a live
    // writer behind a pinned WAL looks "healthy" while the database grows.
    if let Some(storage) = snapshot.storage
        && storage.is_elevated()
    {
        out.push_str(&format!(
            "  WARNING: WAL is {} KiB with {}/{} readers checked out{}\n",
            storage.wal_bytes / 1024,
            storage.active_readers,
            storage.reader_capacity,
            storage
                .oldest_reader_ms
                .map(|age| format!(" (oldest snapshot {age} ms old)"))
                .unwrap_or_default(),
        ));
    }
    // Durability health (D4): visible in the operator's first line
    // of view, never log-only.
    if let Some(health) = &snapshot.persistence_health
        && !health.is_healthy()
    {
        let state = match health {
            nuo_protocol::monitor::PersistenceHealth::Recovering { .. } => "recovering",
            nuo_protocol::monitor::PersistenceHealth::Down { .. } => "down",
            nuo_protocol::monitor::PersistenceHealth::Healthy => unreachable!("filtered above"),
        };
        let detail = health.detail().unwrap_or_default();
        out.push_str(&format!(
            "  WARNING: persistence writer is {state}: {detail}\n"
        ));
    }
    if !snapshot.tasks.is_empty() {
        out.push_str(&format!("  {} server task(s):\n", snapshot.tasks.len()));
        out.push_str(&format!(
            "    {:<16} {:<12} {:<28} {}\n",
            "TASK", "STATE", "LABEL", "LATEST"
        ));
        for t in &snapshot.tasks {
            let state = match &t.state {
                nuo_protocol::JobState::Running { .. } => "running",
                nuo_protocol::JobState::Ready { .. } => "ready",
                nuo_protocol::JobState::Succeeded { .. } => "done",
                nuo_protocol::JobState::Failed { .. } => "failed",
                nuo_protocol::JobState::Killed { .. } => "killed",
                nuo_protocol::JobState::TimedOut { .. } => "timed out",
                nuo_protocol::JobState::Queued => "queued",
            };
            let latest = t.latest_output.as_deref().unwrap_or("");
            let latest = if latest.chars().count() > 30 {
                format!("{}…", latest.chars().take(29).collect::<String>())
            } else {
                latest.to_string()
            };
            out.push_str(&format!(
                "    {:<16} {:<12} {:<28} {}\n",
                short_id(&t.id),
                state,
                truncate_chars(&t.label, 28),
                latest
            ));
        }
    }
    if snapshot.threads.is_empty() {
        out.push_str("  (all quiet — no running or blocked sessions)\n");
        out.push_str("\nTip: Run `nuo thread ls` for full thread history, or `nuo status --diagnostic` for transport internals.\n");
        return out;
    }
    out.push_str(&format!(
        "  {:<10} {:<14} {:<9} {:<7} {:>6} {:<9} {}\n",
        "THREAD", "STATUS", "HOSTING", "ROUND", "OUT", "ELAPSED", "DETAIL"
    ));
    for row in &snapshot.threads {
        out.push_str(&format!(
            "  {:<10} {:<14} {:<9} {:<7} {:>6} {:<9} {}\n",
            short_id(&row.id),
            row.status.as_str(),
            hosting_cell(row),
            round_turn(row),
            row.output_tokens,
            fmt_elapsed(row_elapsed_ms(row)),
            detail(row),
        ));
    }
    out.push_str("\nTip: Run `nuo thread ls` for full thread history, or `nuo status --diagnostic` for transport internals.\n");
    out
}

/// How the row's session is driven. Every session is
/// server-held, so this is always `hosted`; the column stays so older
/// servers' rows (which may omit `hosting`) still render.
fn hosting_cell(row: &MonitoredThread) -> String {
    match row.hosting {
        ThreadHosting::Hosted => "hosted".to_string(),
        ThreadHosting::Dormant => "dormant".to_string(),
    }
}

/// `round 3 › turn 2` while a round runs; `round 3` once it settled; `–`
/// before the first round.
fn round_turn(row: &MonitoredThread) -> String {
    match (row.round, row.turn) {
        (0, _) => "–".to_string(),
        (round, Some(turn)) => format!("{round} › {turn}"),
        (round, None) => format!("{round}"),
    }
}

fn detail(row: &MonitoredThread) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(tool) = &row.current_tool {
        parts.push(format!("tool {tool}"));
    }
    if let Some(note) = &row.note {
        parts.push(note.clone());
    } else if row.status == ThreadActivity::Running
        && let Some(activity) = &row.activity
    {
        parts.push(activity.clone());
    }
    if let Some(tokens) = row.context_tokens {
        parts.push(format!("ctx {}", fmt_k(tokens)));
    }
    if parts.is_empty() {
        parts.push(truncate(&row.overview, 60));
    }
    parts.join(" | ")
}

fn truncate_chars(s: &str, n: usize) -> String {
    if s.chars().count() > n {
        format!("{}…", s.chars().take(n - 1).collect::<String>())
    } else {
        s.to_string()
    }
}

fn short_id(id: &str) -> String {
    id.chars().take(8).collect()
}

/// How long the row's round has been running, derived here from the wire's
/// `round_started_at_ms` and this process's clock.
///
/// The wire carries the cause (when the round started), never a ticking
/// duration: a value that changes by itself on every read cannot be diffed or
/// deduplicated (`[INV-FLOW-03]`).
fn row_elapsed_ms(row: &MonitoredThread) -> u64 {
    let Some(started) = row.round_started_at_ms else {
        return 0;
    };
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    now_ms.saturating_sub(started)
}

fn fmt_elapsed(ms: u64) -> String {
    if ms == 0 {
        return "–".to_string();
    }
    let secs = ms / 1000;
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        format!("{}m{:02}s", secs / 60, secs % 60)
    } else {
        format!("{}h{:02}m", secs / 3600, (secs % 3600) / 60)
    }
}

fn fmt_k(tokens: usize) -> String {
    if tokens >= 1000 {
        format!("{:.1}k", tokens as f64 / 1000.0)
    } else {
        tokens.to_string()
    }
}

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod persistence_health_tests {
    use super::*;
    use nuo_protocol::monitor::PersistenceHealth;

    #[test]
    fn table_warns_when_the_persistence_writer_is_down() {
        let mut snap = MonitorSnapshot {
            server_id: "srv-test-1".into(),
            server_phase: nuo_protocol::ServerPhase::Ready,
            project_root: "/home/u/proj".into(),
            server_started_at: 50,
            threads: Vec::new(),
            tasks: Vec::new(),
            storage: None,
            persistence_health: Some(PersistenceHealth::Down {
                attempt: 6,
                since_ms: 1_000,
                error: "engine open failed: database is locked".into(),
            }),
        };
        let rendered = table(&snap);
        assert!(
            rendered.contains("persistence writer is down"),
            "degraded durability must surface in `nuo status`: {rendered:?}"
        );
        assert!(rendered.contains("database is locked"), "cause must render");

        // Healthy (and absence) render no warning line.
        snap.persistence_health = Some(PersistenceHealth::Healthy);
        assert!(!table(&snap).contains("WARNING: persistence"));
        snap.persistence_health = None;
        assert!(!table(&snap).contains("WARNING: persistence"));
    }
}

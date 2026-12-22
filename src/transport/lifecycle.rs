//! Discovery, liveness and diagnostics.

use super::control::control_with_reply_with_timeout;
use super::*;

const LIVENESS_TIMEOUT: Duration = Duration::from_millis(500);

/// Attach first-frame liveness deadline.
///
/// `[INV-ATTACH-03]`: the server acknowledges with `Welcome` before
/// any store load, harness build, skill scan, hook, or credential work. This is
/// therefore a liveness deadline, not a completion deadline — a timeout means
/// the server never spoke, not that a session is slow.
pub(super) const ATTACH_ACK_TIMEOUT: Duration = Duration::from_secs(5);
/// Default budget for a request and its application reply.
pub(super) const CONTROL_REPLY_TIMEOUT: Duration = Duration::from_secs(10);
/// Role-scoped history purge can delete thousands of rows and must wait for
/// each resident driver to unwind. It is a bounded server operation, but not a
/// 10-second one; the dedicated budget keeps a large legitimate purge from
/// looking like a dead peer.
const PURGE_REPLY_TIMEOUT: Duration = Duration::from_secs(600);
/// Stopping a scope waits for driver teardown and SessionEnd hooks.
const STOP_REPLY_TIMEOUT: Duration = Duration::from_secs(120);
use nuo_host::env_default_port;

pub use discovery::discover;
pub(super) use discovery::discover_at;
pub fn is_process_alive(pid: u32) -> bool {
    nuo_host::process::process_identity(pid).is_ok()
}

/// The role-scoped history listing: durable rows plus live status.
pub async fn list_threads(
    info: &Discovery,
    filter: nuo_protocol::ThreadFilter,
) -> Result<Vec<nuo_protocol::MonitoredThread>, String> {
    let reply = control_with_reply_with_timeout(
        info,
        ControlRequest::ListThreads { filter },
        CONTROL_REPLY_TIMEOUT,
    )
    .await?;
    serde_json::from_str(&reply).map_err(|e| format!("invalid thread listing reply: {e}"))
}

/// Stop hosted threads without deleting their history.
pub async fn stop_threads(
    info: &Discovery,
    filter: Option<nuo_protocol::ThreadFilter>,
    ids: Vec<String>,
) -> Result<nuo_protocol::ThreadRemovalReport, String> {
    let reply = control_with_reply_with_timeout(
        info,
        ControlRequest::StopThreads { filter, ids },
        STOP_REPLY_TIMEOUT,
    )
    .await?;
    serde_json::from_str(&reply).map_err(|e| format!("invalid stop report: {e}"))
}

/// Permanently delete durable thread history in the selected scope.
pub async fn purge_threads(
    info: &Discovery,
    filter: Option<nuo_protocol::ThreadFilter>,
    ids: Vec<String>,
) -> Result<nuo_protocol::ThreadRemovalReport, String> {
    let reply = control_with_reply_with_timeout(
        info,
        ControlRequest::PurgeThreads { filter, ids },
        PURGE_REPLY_TIMEOUT,
    )
    .await?;
    serde_json::from_str(&reply).map_err(|e| format!("invalid purge report: {e}"))
}

pub fn startup_log_path() -> PathBuf {
    let dirs = nuo_host::paths::get();
    dirs.state_dir.join("log").join("server-startup.log")
}

pub async fn ensure_server(explicit_port: Option<u16>) -> Result<Discovery, String> {
    if let Some(info) = discover().await {
        info.check_protocol()?;
        return Ok(info);
    }

    // Active local commands may wake a supervisor-owned socket unit by making
    // one connection attempt. This never spawns a server itself.
    let woken = discovery::wake(explicit_port).await;
    if woken {
        for _ in 0..50 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            if let Some(info) = discover().await {
                info.check_protocol()?;
                return Ok(info);
            }
        }
    }
    Err("nuo-server is not running — start it via your supervisor \
         (for example `systemctl --user start nuo-server.service`) or run `nuo-server` directly"
        .to_string())
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct ServerDiagnostics {
    /// Active sandbox posture (`production`, `dev (...)`, or `isolated (NUO_HOME)`)
    /// ( `[INV-DEV-04]`).
    #[serde(default)]
    pub sandbox: String,
    pub instance_dir: PathBuf,
    pub default_port: u16,
    pub discovery_path: PathBuf,
    pub discovery_record: Option<Discovery>,
    pub discovery_valid: bool,
    pub lock_path: PathBuf,
    pub lock_held: bool,
    pub lock_holder_pid: Option<u32>,
    pub lock_holder_alive: bool,
    pub local_endpoint: Option<nuo_host::ipc::LocalEndpoint>,
    pub local_endpoint_exists: bool,
    pub local_endpoint_connectable: bool,
    pub tcp_port: u16,
    pub tcp_listening: bool,
    /// `true` when diagnostics attempted a bounded `Wire::Hello` probe against
    /// a compatible live endpoint. If `live_probe_attempted && live_phase.is_none()`,
    /// the socket accepted a connection but failed to answer `Hello`.
    #[serde(default)]
    pub live_probe_attempted: bool,
    /// Live server lifecycle phase reported by a bounded `Wire::Hello` probe
    /// ( `[INV-SRVPHASE-08]`). `None` if no live server answered.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub live_phase: Option<ServerPhase>,
    /// Live durability-health state reported by the `Wire::Hello` probe.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub live_persistence_health: Option<nuo_protocol::PersistenceHealth>,
    pub startup_log_path: PathBuf,
    pub last_startup_log: Option<String>,
    pub recent_events: Vec<nuo_host::diagnostics::DiagnosticEvent>,
}

/// Bounded `Wire::Hello` probe used by [`diagnose_server`] so diagnostics
/// report the server's actual [`ServerPhase`] and [`nuo_protocol::PersistenceHealth`]
/// instead of inferring health from socket reachability alone
/// ( `[INV-SRVPHASE-08]`).
async fn probe_live_hello(
    info: &Discovery,
) -> Option<(ServerPhase, Option<nuo_protocol::PersistenceHealth>)> {
    const PROBE_TIMEOUT: Duration = Duration::from_millis(500);
    let fut = async {
        let (mut sink, mut source) = super::attach::dial_local_wire(info).await.ok()?;
        let hello = super::attach::exchange_hello(&mut sink, &mut source, None, Default::default())
            .await
            .ok()?;
        Some((hello.phase, hello.persistence_health))
    };
    tokio::time::timeout(PROBE_TIMEOUT, fut)
        .await
        .ok()
        .flatten()
}

pub async fn diagnose_server(sandbox: impl Into<String>) -> ServerDiagnostics {
    let discovery_path = discovery::global_discovery_path();
    let validated_record = discover_at(&discovery_path).await;
    let discovery_valid = validated_record.is_some();
    let raw_record = tokio::task::spawn_blocking(discovery::read)
        .await
        .ok()
        .flatten();
    let lock_path = discovery::global_lock_path();
    let lock_held = nuo_host::lock::ProcessLock::is_locked(&lock_path);
    let lock_holder_pid = nuo_host::lock::ProcessLock::probe_holder(&lock_path);
    let lock_holder_alive = lock_holder_pid.map(is_process_alive).unwrap_or(false);

    let local_endpoint = validated_record
        .as_ref()
        .or(raw_record.as_ref())
        .and_then(|r| r.local_endpoint.clone())
        .or_else(|| discovery::default_local_endpoint().ok());
    // A probe of an unadvertised socket can activate an idle supervisor.
    let local_probe = match validated_record
        .as_ref()
        .and_then(|r| r.local_endpoint.clone())
    {
        Some(endpoint) => {
            tokio::time::timeout(LIVENESS_TIMEOUT, nuo_host::ipc::probe_async(&endpoint))
                .await
                .unwrap_or_default()
        }
        None => Default::default(),
    };

    let default_port = env_default_port();
    let port = validated_record
        .as_ref()
        .map(|d| d.port)
        .or_else(|| raw_record.as_ref().map(|d| d.port))
        .unwrap_or(default_port);

    let tcp_listening = if discovery_valid && port > 0 {
        let tcp_addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
        tokio::time::timeout(
            Duration::from_millis(200),
            tokio::net::TcpStream::connect(tcp_addr),
        )
        .await
        .is_ok_and(|res| res.is_ok())
    } else {
        false
    };

    let (live_probe_attempted, live_phase, live_persistence_health) =
        match validated_record.as_ref() {
            Some(info) if info.check_protocol().is_ok() => match probe_live_hello(info).await {
                Some((phase, health)) => (true, Some(phase), health),
                None => (true, None, None),
            },
            _ => (false, None, None),
        };

    let startup_log = startup_log_path();
    let last_startup_log = tokio::fs::read_to_string(&startup_log)
        .await
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let discovery_record = validated_record.or(raw_record).map(|mut record| {
        record.token = None;
        record
    });

    ServerDiagnostics {
        sandbox: sandbox.into(),
        instance_dir: discovery::instance_dir(),
        default_port,
        discovery_path,
        discovery_record,
        discovery_valid,
        lock_path,
        lock_held,
        lock_holder_pid,
        lock_holder_alive,
        local_endpoint,
        local_endpoint_exists: local_probe.exists,
        local_endpoint_connectable: local_probe.connectable,
        tcp_port: port,
        tcp_listening,
        live_probe_attempted,
        live_phase,
        live_persistence_health,
        startup_log_path: startup_log,
        last_startup_log,
        recent_events: nuo_host::diagnostics::recent_events(8),
    }
}

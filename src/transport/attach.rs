//! Unified `Hello` → `ServerHello` transport link, multiplexed thread
//! subscriptions, and same-connection control verbs.

use super::control::ControlOutcome;
use super::lifecycle::{ATTACH_ACK_TIMEOUT, CONTROL_REPLY_TIMEOUT};
use super::ready;
use super::*;
use futures::future::Either::{Left as Inbound, Right as Outbound};
use nuo_protocol::wire::{Generations, HelloError};
use nuo_protocol::{
    ControlRequest, MonitorAction, MonitorEvent, ServerPhase, ThreadOverview, ThreadTarget,
};
use std::collections::HashMap;

use tokio::sync::oneshot;

/// A failed attach, subscription, or control verb.
///
/// `[INV-ATTACH-01]`: `code` is the server's machine-readable taxonomy, carried
/// verbatim from `Wire::Error` / `Wire::ControlReply`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttachError {
    pub code: Option<String>,
    pub message: String,
    /// `true` when the failure originated at the transport/framing layer
    /// (connect, timeout, EOF, or undecodable handshake), `false` when the
    /// server spoke an explicit refusal frame.
    is_transport: bool,
}

impl AttachError {
    /// A transport-level failure without a server refusal code.
    pub(super) fn transport(message: impl Into<String>) -> Self {
        Self {
            code: None,
            message: message.into(),
            is_transport: true,
        }
    }

    /// An explicit server refusal from `Wire::Error`.
    pub(crate) fn server_refusal(code: Option<String>, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            is_transport: false,
        }
    }

    /// The refusal code, without the `Option` ceremony at every call site.
    pub fn code(&self) -> Option<&str> {
        self.code.as_deref()
    }

    /// Whether this failure originated in transport/framing rather than an
    /// explicit `Wire::Error` refusal from the server.
    pub fn is_transport_failure(&self) -> bool {
        self.is_transport
    }

    /// Whether the target session provably no longer exists (`ERR_SESSION_GONE`).
    pub fn is_session_gone(&self) -> bool {
        self.code() == Some(nuo_protocol::ERR_SESSION_GONE)
    }

    /// Whether the target session exists durably but could not be assembled
    /// (`ERR_SESSION_UNRESUMABLE`).
    pub fn is_session_unresumable(&self) -> bool {
        self.code() == Some(nuo_protocol::ERR_SESSION_UNRESUMABLE)
    }

    /// Whether the server refused because it is still initializing.
    pub fn is_server_not_ready(&self) -> bool {
        self.code() == Some(nuo_protocol::ERR_SERVER_NOT_READY)
    }

    /// Whether the server refused because it is shutting down.
    pub fn is_server_draining(&self) -> bool {
        self.code() == Some(nuo_protocol::ERR_SERVER_DRAINING)
    }

    /// Whether the server refused because it entered a fatal failed state.
    pub fn is_server_failed(&self) -> bool {
        self.code() == Some(nuo_protocol::ERR_SERVER_FAILED)
    }
}

impl std::fmt::Display for AttachError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for AttachError {}

impl From<AttachError> for String {
    fn from(error: AttachError) -> Self {
        error.message
    }
}

pub use nuo_protocol::wire::ServerHelloInfo;

/// Why the link ended — the fact a disclosure branches on, as opposed to the
/// text it prints.
///
/// The two kinds need different sentences: a transport drop leaves the session
/// running on the server, an orderly server shutdown does not. Collapsing them
/// into one string forced the notice to claim the session was safe even while
/// the server was draining.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkLoss {
    /// The connection failed or closed without the server saying why.
    Transport(String),
    /// The server closed the link because it is draining or shutting down.
    ServerShutdown(String),
}

impl LinkLoss {
    /// The transport's own detail text, for diagnostics and detail rows.
    pub fn detail(&self) -> &str {
        match self {
            Self::Transport(detail) | Self::ServerShutdown(detail) => detail,
        }
    }
}

impl std::fmt::Display for LinkLoss {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.detail())
    }
}

/// Where an attached reader records the *transport* or *drain* failure that ended it.
pub type LinkLostMarker = Arc<Mutex<Option<LinkLoss>>>;

/// Structured link-level events delivered from a live unified connection
/// alongside `AgentResponse` and `MonitorEvent` ( `[INV-ATTACH-01]`).
#[derive(Debug, Clone)]
pub enum LinkEvent {
    /// Server explicitly refused a `Wire::Subscribe` (or emitted a non-control
    /// `Wire::Error`) with its machine-readable refusal code preserved.
    SubscribeRefused(AttachError),
    /// Server answered an ambiguous auto-attach `Wire::Subscribe` with
    /// candidate threads (`Wire::Pick`).
    PickRequired(Vec<ThreadOverview>),
}

/// One outbound frame sent from the client over a unified multiplexed
/// connection ( `[INV-MUX-04]` `[INV-SRVPHASE-04]`).
#[derive(Debug)]
pub enum ClientOutbound {
    /// Route an [`AgentRequest`] to `thread_id` (`None` requires exactly one live subscription).
    Request {
        thread_id: Option<String>,
        request: AgentRequest,
    },
    /// Subscribe this connection to a thread (create new, attach, or picker)
    /// without disturbing existing subscriptions.
    Subscribe {
        target: ThreadTarget,
        project: Option<std::path::PathBuf>,
    },
    /// Detach a subscribed thread from this connection.
    Unsubscribe { thread_id: String },
    /// Execute a session-free [`ControlRequest`] over the existing unified
    /// connection — works identically for local and `--remote` clients.
    Control {
        request: ControlRequest,
        reply_tx: oneshot::Sender<Result<ControlOutcome, AttachError>>,
    },
}

impl ClientOutbound {
    /// Extract the inner [`AgentRequest`] when this frame is a domain request.
    pub fn into_request(self) -> Option<AgentRequest> {
        match self {
            Self::Request { request, .. } => Some(request),
            Self::Subscribe { .. } | Self::Unsubscribe { .. } | Self::Control { .. } => None,
        }
    }

    /// Borrow the inner [`AgentRequest`] when this frame is a domain request.
    pub fn as_request(&self) -> Option<&AgentRequest> {
        match self {
            Self::Request { request, .. } => Some(request),
            Self::Subscribe { .. } | Self::Unsubscribe { .. } | Self::Control { .. } => None,
        }
    }
}

impl From<AgentRequest> for ClientOutbound {
    fn from(request: AgentRequest) -> Self {
        Self::Request {
            thread_id: None,
            request,
        }
    }
}

/// Issue a [`ControlRequest`] over an existing unified client link (`req_tx`)
/// with a bounded reply deadline ( `[INV-SRVPHASE-04]`).
pub async fn send_control_over_link(
    tx: &mpsc::Sender<ClientOutbound>,
    request: ControlRequest,
) -> Result<ControlOutcome, String> {
    let (reply_tx, reply_rx) = oneshot::channel();
    // The outbound path is backpressured, never dropped: a full outbox parks
    // the caller until the link task drains one frame, and queueing + reply
    // share one deadline.
    let deadline = tokio::time::Instant::now() + CONTROL_REPLY_TIMEOUT;
    tokio::time::timeout_at(
        deadline,
        tx.send(ClientOutbound::Control { request, reply_tx }),
    )
    .await
    .map_err(|_| "timed out queueing a control request to the server".to_string())?
    .map_err(|_| "server closed connection before queueing the control request".to_string())?;
    tokio::time::timeout_at(deadline, reply_rx)
        .await
        .map_err(|_| "timed out waiting for control reply from server".to_string())?
        .map_err(|_| "server closed connection before answering control request".to_string())?
        .map_err(|e| e.message)
}

/// A live session-free connection established via `Wire::Hello` → `Wire::ServerHello`
/// ( `[INV-SRVPHASE-02]`, `[INV-SRVPHASE-04]`).
pub struct ServerLink {
    pub hello: ServerHelloInfo,
    pub req_tx: mpsc::Sender<ClientOutbound>,
    pub resp_rx: mpsc::Receiver<AgentResponse>,
    pub monitor_rx: mpsc::Receiver<MonitorEvent>,
    pub link_event_rx: mpsc::Receiver<LinkEvent>,
    /// Resolves immediately when the underlying connection reader ends:
    /// `None` after an explicit `AgentResponse::Exit`, or `Some(loss)` on a
    /// transport drop or an orderly server shutdown.
    pub closed_rx: oneshot::Receiver<Option<LinkLoss>>,
    pub link_lost: LinkLostMarker,
}

#[allow(clippy::large_enum_variant)]
pub enum Handshake {
    Attached {
        req_tx: mpsc::Sender<ClientOutbound>,
        resp_rx: mpsc::Receiver<AgentResponse>,
        monitor_rx: mpsc::Receiver<MonitorEvent>,
        server_hello: ServerHelloInfo,
        link_lost: LinkLostMarker,
        session_id: String,
        /// Readiness at the moment of subscription acknowledgement.
        /// `[INV-ATTACH-04]` makes the post-snapshot `ThreadPhase::Ready`
        /// the gate for input.
        phase: nuo_protocol::ThreadPhase,
    },
    Pick(Vec<ThreadOverview>),
}

pub type AttachResult = Result<Handshake, AttachError>;
pub type ServerLinkResult = Result<ServerLink, AttachError>;

/// Open a raw wire transport stream to a local server (IPC first, TCP fallback).
pub(super) async fn dial_local_wire(
    info: &Discovery,
) -> Result<(BoxWireSink, BoxWireStream), AttachError> {
    info.check_protocol().map_err(|message| {
        AttachError::server_refusal(Some(nuo_protocol::ERR_PROTOCOL_MISMATCH.into()), message)
    })?;
    if let Some(endpoint) = info.local_endpoint.clone()
        && let Ok(stream) = nuo_host::ipc::connect(&endpoint).await
    {
        return Ok(native_framed_split(stream));
    }
    if info.port == 0 {
        return Err(AttachError::transport(
            "local IPC is unreachable and the server advertises no TCP port",
        ));
    }
    let url = format!("ws://127.0.0.1:{}/", info.port);
    connect_ws_wire(
        &url,
        info.token.as_deref(),
        netune::WsSessionConfig::default(),
    )
    .await
    .map_err(AttachError::transport)
}

/// Complete `Wire::Hello` → `Wire::ServerHello` and spawn the unified full-duplex
/// connection task for a [`ServerLink`].
pub(super) async fn finish_server_hello(
    parts: (BoxWireSink, BoxWireStream),
    monitor: Option<MonitorAction>,
) -> ServerLinkResult {
    let (mut wire_sink, mut wire_source) = parts;
    let hello_info = exchange_hello(
        &mut wire_sink,
        &mut wire_source,
        monitor,
        Default::default(),
    )
    .await?;

    let (req_out_tx, req_out_rx) = mpsc::channel::<ClientOutbound>(256);
    let (resp_in_tx, resp_in_rx) = mpsc::channel::<AgentResponse>(256);
    let (mon_in_tx, mon_in_rx) = mpsc::channel::<MonitorEvent>(256);
    let (link_ev_tx, link_ev_rx) = mpsc::channel::<LinkEvent>(256);
    let (closed_tx, closed_rx) = oneshot::channel::<Option<LinkLoss>>();

    if let Some(snap) = hello_info.monitor.clone() {
        let _ = mon_in_tx.try_send(MonitorEvent::Snapshot(snap));
    }

    let link_lost_marker: LinkLostMarker = Arc::new(Mutex::new(None));
    spawn_link(
        wire_sink,
        wire_source,
        req_out_rx,
        resp_in_tx,
        mon_in_tx,
        Some(link_ev_tx),
        Some(closed_tx),
        Arc::clone(&link_lost_marker),
        None,
        1,
    );

    Ok(ServerLink {
        hello: hello_info,
        req_tx: req_out_tx,
        resp_rx: resp_in_rx,
        monitor_rx: mon_in_rx,
        link_event_rx: link_ev_rx,
        closed_rx,
        link_lost: link_lost_marker,
    })
}

#[cfg(test)]
pub(super) async fn finish_handshake_with_project(
    parts: (BoxWireSink, BoxWireStream),
    target: ThreadTarget,
    project: Option<std::path::PathBuf>,
) -> AttachResult {
    finish_handshake_with_options(parts, target, project, None, Default::default()).await
}

pub(super) async fn finish_handshake_with_options(
    parts: (BoxWireSink, BoxWireStream),
    target: ThreadTarget,
    project: Option<std::path::PathBuf>,
    monitor: Option<MonitorAction>,
    posture: HumanChannelPosture,
) -> AttachResult {
    let (mut wire_sink, mut wire_source) = parts;

    let mut hello_info = exchange_hello(&mut wire_sink, &mut wire_source, monitor, posture).await?;
    let mut buffered_monitor: Vec<MonitorEvent> = Vec::new();
    if let Some(snap) = hello_info.monitor.clone() {
        buffered_monitor.push(MonitorEvent::Snapshot(snap));
    }

    // If the server is still completing bounded local initialization, wait on
    // its live `ServerPhaseChanged` stream via the shared progress-aware
    // watchdog before subscribing ( `[INV-SRVPHASE-03]`).
    if hello_info.phase.is_initializing() {
        hello_info.phase = ready::await_server_ready(
            &mut wire_source,
            hello_info.phase,
            Some(&mut buffered_monitor),
            ready::INIT_HARD_CAP,
        )
        .await?;
    }

    match &hello_info.phase {
        ServerPhase::Failed { code, message } => {
            return Err(AttachError::server_refusal(
                code.clone()
                    .or_else(|| Some(nuo_protocol::ERR_SERVER_FAILED.to_string())),
                format!("server startup failed: {message}"),
            ));
        }
        ServerPhase::Draining { reason } => {
            let msg = match reason {
                Some(r) => format!("server is shutting down ({r})"),
                None => "server is shutting down".to_string(),
            };
            return Err(AttachError::server_refusal(
                Some(nuo_protocol::ERR_SERVER_DRAINING.to_string()),
                msg,
            ));
        }
        _ => {}
    }

    let request_id = 1;
    enum SubscribeReply {
        Subscribed {
            session_id: String,
            generation: u64,
            phase: nuo_protocol::ThreadPhase,
        },
        Pick(Vec<ThreadOverview>),
    }

    let reply = tokio::time::timeout(ATTACH_ACK_TIMEOUT, async {
        wire_sink
            .send(Wire::Subscribe {
                request_id,
                target,
                project,
            })
            .await
            .map_err(|e| AttachError::transport(format!("wire send subscribe: {e}")))?;

        loop {
            match wire_source.next().await {
                Some(Ok(WireFrame::Wire(wire))) => match wire {
                    Wire::Subscribed {
                        request_id: rid,
                        thread_id,
                        generation,
                        phase,
                    } if rid == request_id => {
                        return Ok(SubscribeReply::Subscribed {
                            session_id: thread_id,
                            generation,
                            phase,
                        });
                    }
                    Wire::Pick {
                        request_id: rid,
                        threads,
                    } if rid == request_id => {
                        return Ok(SubscribeReply::Pick(threads));
                    }
                    Wire::Error {
                        request_id: rid,
                        message,
                        code,
                    } if rid.is_none() || rid == Some(request_id) => {
                        return Err(AttachError::server_refusal(
                            code,
                            format!("server rejected the attach: {message}"),
                        ));
                    }
                    Wire::Monitor { event } => {
                        // The handshake owns these frames (there is no consumer
                        // to stall yet), so buffering them cannot be a queue
                        // overflow — only a server that floods a handshake is
                        // a problem, and that is the server's failure, not the
                        // consumer's (`[INV-FLOW-02]`).
                        buffered_monitor.push(event);
                    }
                    other => {
                        return Err(AttachError::transport(format!(
                            "unexpected frame before Subscribed: {other:?}"
                        )));
                    }
                },
                Some(Ok(WireFrame::Undecodable { envelope, detail })) => {
                    return Err(AttachError::transport(format!(
                        "server sent a frame this client cannot decode{}: {detail}",
                        envelope
                            .map(|tag| format!(" (envelope `{tag}`)"))
                            .unwrap_or_default()
                    )));
                }
                Some(Err(error)) => {
                    return Err(AttachError::transport(format!(
                        "wire recv during subscribe: {error}"
                    )));
                }
                None => return Err(AttachError::transport("server closed the connection")),
            }
        }
    })
    .await
    .map_err(|_| {
        AttachError::transport(
            "server did not acknowledge the thread subscription within the liveness window",
        )
    })??;

    let (session_id, generation, phase) = match reply {
        SubscribeReply::Subscribed {
            session_id,
            generation,
            phase,
        } => (session_id, generation, phase),
        SubscribeReply::Pick(sessions) => {
            let _ = wire_sink.close().await;
            return Ok(Handshake::Pick(sessions));
        }
    };

    let (req_out_tx, req_out_rx) = mpsc::channel::<ClientOutbound>(256);
    let (resp_in_tx, resp_in_rx) = mpsc::channel::<AgentResponse>(256);
    let (mon_in_tx, mon_in_rx) = mpsc::channel::<MonitorEvent>(256);
    for event in buffered_monitor {
        mon_in_tx
            .try_send(event)
            .map_err(|_| AttachError::transport("too many monitor events before subscription"))?;
    }

    let link_lost_marker: LinkLostMarker = Arc::new(Mutex::new(None));
    spawn_link(
        wire_sink,
        wire_source,
        req_out_rx,
        resp_in_tx,
        mon_in_tx,
        None,
        None,
        Arc::clone(&link_lost_marker),
        Some((session_id.clone(), generation)),
        2,
    );

    Ok(Handshake::Attached {
        req_tx: req_out_tx,
        resp_rx: resp_in_rx,
        monitor_rx: mon_in_rx,
        server_hello: hello_info,
        link_lost: link_lost_marker,
        session_id,
        phase,
    })
}

pub(super) async fn exchange_hello(
    wire_sink: &mut BoxWireSink,
    wire_source: &mut BoxWireStream,
    monitor: Option<MonitorAction>,
    posture: HumanChannelPosture,
) -> Result<ServerHelloInfo, AttachError> {
    let hello = Wire::hello(env!("CARGO_PKG_VERSION"), posture, monitor);
    tokio::time::timeout(ATTACH_ACK_TIMEOUT, async {
        wire_sink
            .send(hello)
            .await
            .map_err(|e| AttachError::transport(format!("wire send hello: {e}")))?;

        match wire_source.next().await {
            Some(Ok(frame)) => ServerHelloInfo::decode(frame).map_err(|err| match err {
                HelloError::Refused { code, message } => AttachError::server_refusal(
                    code,
                    format!("server rejected the handshake: {message}"),
                ),
                HelloError::Invalid(msg) => AttachError::transport(msg),
            }),
            Some(Err(error)) => Err(AttachError::transport(format!(
                "wire recv during handshake: {error}"
            ))),
            None => Err(AttachError::transport("server closed the connection")),
        }
    })
    .await
    .map_err(|_| {
        AttachError::transport(
            "server did not acknowledge Hello within the liveness window \
             (the server may be starting, wedged, or speaking a different protocol)",
        )
    })?
}

#[allow(clippy::too_many_arguments)]
fn spawn_link(
    mut wire_sink: BoxWireSink,
    mut wire_source: BoxWireStream,
    mut req_out_rx: mpsc::Receiver<ClientOutbound>,
    resp_in_tx: mpsc::Sender<AgentResponse>,
    mon_in_tx: mpsc::Sender<MonitorEvent>,
    link_ev_tx: Option<mpsc::Sender<LinkEvent>>,
    closed_tx: Option<oneshot::Sender<Option<LinkLoss>>>,
    link_lost_marker: LinkLostMarker,
    initial_thread: Option<(String, u64)>,
    initial_request_id: u64,
) {
    tokio::spawn(async move {
        let mut exit_seen = false;
        let mut drain_msg: Option<LinkLoss> = None;
        let mut next_req_id = initial_request_id;
        let mut pending_controls =
            HashMap::<u64, oneshot::Sender<Result<ControlOutcome, AttachError>>>::new();
        let mut generations = Generations::default();
        if let Some((tid, generation)) = initial_thread {
            generations.accept(&tid, generation);
        }
        let mut failure = None;
        loop {
            // The wire → consumer path is **lossless and backpressured**
            // (`[INV-FLOW-01]`): a consumer that cannot keep up slows this task
            // down, which stops reading the socket, which fills the server's
            // write buffer, which stops the server. That is the entire
            // flow-control story — no frame is dropped, and a slow consumer is
            // never a link failure.
            //
            // The only way `send` fails is a *closed* receiver: the consumer is
            // gone because this client is shutting down. That is a clean exit,
            // not a transport fault.
            macro_rules! deliver {
                ($tx:expr,$value:expr) => {
                    if $tx.send($value).await.is_err() {
                        exit_seen = true;
                        break;
                    }
                };
            }
            let frame = tokio::select! {
                outbound = req_out_rx.recv() => Outbound(outbound),
                inbound = wire_source.next() => Inbound(inbound),
            };
            let frame = match frame {
                Inbound(Some(frame)) => frame,
                Inbound(None) => break,
                Outbound(outbound) => {
                    let Some(outbound) = outbound else {
                        exit_seen = true;
                        break;
                    };
                    let wire = match outbound {
                        ClientOutbound::Request { thread_id, request } => {
                            let Some(thread_id) = thread_id.or_else(|| generations.sole_thread())
                            else {
                                deliver!(
                                    resp_in_tx,
                                    AgentResponse::Error(
                                        "Select a thread before sending a request".into()
                                    )
                                );
                                continue;
                            };
                            Wire::Request { thread_id, request }
                        }
                        ClientOutbound::Subscribe { target, project } => {
                            let request_id = next_req_id;
                            next_req_id += 1;
                            Wire::Subscribe {
                                request_id,
                                target,
                                project,
                            }
                        }
                        ClientOutbound::Unsubscribe { thread_id } => {
                            generations.retire(&thread_id);
                            Wire::Unsubscribe { thread_id }
                        }
                        ClientOutbound::Control { request, reply_tx } => {
                            let request_id = next_req_id;
                            next_req_id += 1;
                            pending_controls.retain(|_, tx| !tx.is_closed());
                            if reply_tx.is_closed() {
                                continue;
                            }
                            pending_controls.insert(request_id, reply_tx);
                            Wire::Control {
                                request_id,
                                request,
                            }
                        }
                    };
                    match tokio::time::timeout(CONTROL_REPLY_TIMEOUT, wire_sink.send(wire)).await {
                        Ok(Ok(())) => continue,
                        Ok(Err(error)) => {
                            failure =
                                Some(LinkLoss::Transport(format!("wire send failed: {error}")))
                        }
                        Err(_) => failure = Some(LinkLoss::Transport("wire send timed out".into())),
                    }
                    break;
                }
            };
            match frame {
                Ok(WireFrame::Wire(Wire::Response {
                    thread_id,
                    response,
                    generation,
                })) => {
                    if !generations.accept_response(&thread_id, generation, &response) {
                        continue;
                    }
                    if let AgentResponse::ThreadPhase(update) = &response
                        && matches!(update.phase, nuo_protocol::ThreadPhase::Failed { .. })
                    {
                        generations.retire(&thread_id);
                    }
                    if matches!(response, AgentResponse::Exit) {
                        generations.retire(&thread_id);
                        if !generations.is_empty() {
                            continue;
                        }
                        exit_seen = true;
                    }
                    deliver!(resp_in_tx, response);
                }
                Ok(WireFrame::Wire(Wire::Subscribed {
                    thread_id,
                    generation,
                    phase,
                    ..
                })) => {
                    if !generations.accept(&thread_id, generation) {
                        continue;
                    }
                    exit_seen = false;
                    {
                        deliver!(
                            resp_in_tx,
                            AgentResponse::ThreadSubscribed { thread_id, phase }
                        );
                    }
                }
                Ok(WireFrame::Wire(Wire::ControlReply {
                    request_id,
                    ok,
                    thread_id,
                    error,
                    code,
                    payload,
                })) => {
                    let waiter = pending_controls.remove(&request_id);
                    if let Some(tx) = waiter {
                        let res = if ok {
                            Ok(ControlOutcome { thread_id, payload })
                        } else {
                            Err(AttachError::server_refusal(
                                code,
                                error.unwrap_or_else(|| "control verb rejected".to_string()),
                            ))
                        };
                        let _ = tx.send(res);
                    }
                }
                Ok(WireFrame::Wire(Wire::Monitor { event })) => {
                    // Record draining explicitly without conflating it with a
                    // user-requested `AgentResponse::Exit`: when the socket
                    // closes after draining, the client sees the honest drain
                    // reason rather than a silent normal exit.
                    if let MonitorEvent::ServerPhaseChanged(ServerPhase::Draining { ref reason }) =
                        event
                    {
                        let msg = match reason {
                            Some(r) if !r.trim().is_empty() => {
                                format!("server is shutting down ({r})")
                            }
                            _ => "server is shutting down".to_string(),
                        };
                        drain_msg = Some(LinkLoss::ServerShutdown(msg));
                    }
                    deliver!(mon_in_tx, event);
                }
                Ok(WireFrame::Wire(Wire::Pick { threads, .. })) => {
                    if let Some(ref ev_tx) = link_ev_tx {
                        deliver!(ev_tx, LinkEvent::PickRequired(threads));
                    } else {
                        deliver!(resp_in_tx, AgentResponse::ThreadsOverview(threads));
                    }
                }
                Ok(WireFrame::Wire(Wire::Error {
                    request_id,
                    code,
                    message,
                })) => {
                    if let Some(rid) = request_id
                        && let Some(tx) = pending_controls.remove(&rid)
                    {
                        let _ = tx.send(Err(AttachError::server_refusal(code, message)));
                        continue;
                    }
                    if let Some(ref ev_tx) = link_ev_tx {
                        deliver!(
                            ev_tx,
                            LinkEvent::SubscribeRefused(AttachError::server_refusal(code, message),)
                        );
                    } else {
                        deliver!(resp_in_tx, AgentResponse::Error(message));
                    }
                }
                Ok(WireFrame::Undecodable { envelope, detail }) => {
                    tracing::warn!(
                        envelope = envelope.as_deref().unwrap_or("<none>"),
                        %detail,
                        "attach: server sent a frame this client cannot decode; \
                         connection retained"
                    );
                    let notice = AgentResponse::Error(format!(
                        "The server sent a message this client does not understand{}. \
                         The connection is still live — stop the `nuo-server` supervisor unit so both \
                         sides come up on the same build.",
                        envelope
                            .map(|tag| format!(" (envelope `{tag}`)"))
                            .unwrap_or_default()
                    ));
                    deliver!(resp_in_tx, notice);
                }
                Ok(WireFrame::Wire(_)) => {
                    tracing::warn!("attach: unexpected post-handshake frame, ignored")
                }
                Err(error) => {
                    tracing::warn!(%error, "attach: wire recv failed; link is down");
                    failure = Some(LinkLoss::Transport(error.to_string()));
                    break;
                }
            }
        }
        req_out_rx.close();
        let closed_reason = drain_msg.or(failure).or_else(|| {
            (!exit_seen)
                .then(|| LinkLoss::Transport("server closed connection unexpectedly".into()))
        });
        *link_lost_marker.lock().unwrap_or_else(|e| e.into_inner()) = closed_reason.clone();
        // Fail any in-flight control requests immediately so callers never hang.
        let err_msg = closed_reason
            .as_ref()
            .map(|loss| loss.detail().to_string())
            .unwrap_or_else(|| "server connection closed".to_string());
        for (_, tx) in pending_controls.drain() {
            let _ = tx.send(Err(AttachError::transport(err_msg.clone())));
        }

        if let Some(tx) = closed_tx {
            let _ = tx.send(closed_reason);
        }
        let _ = tokio::time::timeout(Duration::from_secs(1), wire_sink.close()).await;
    });
}

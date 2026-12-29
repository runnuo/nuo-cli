//! Control-plane verbs over the unified `Hello` → `ServerHello` wire contract

use super::ready;
use super::*;
use std::time::Duration;

/// Typed result of one control verb. `payload` is the verb's JSON-encoded
/// result (`ListThreads`, usage/endpoint reports, Archivist answers); verbs
/// without a result leave it `None`.
#[derive(Debug, Clone, Default)]
pub struct ControlOutcome {
    pub thread_id: Option<String>,
    pub payload: Option<String>,
}

pub(super) async fn control_with_reply_with_timeout(
    info: &Discovery,
    request: ControlRequest,
    timeout: Duration,
) -> Result<String, String> {
    control_outcome_with_timeout(info, request, timeout)
        .await?
        .payload
        .ok_or_else(|| "control verb returned no payload".to_string())
}

async fn control_outcome_with_timeout(
    info: &Discovery,
    request: ControlRequest,
    timeout: Duration,
) -> Result<ControlOutcome, String> {
    let connect_deadline = tokio::time::Instant::now() + timeout;

    if let Some(endpoint) = info.local_endpoint.clone()
        && let Ok(Ok(stream)) =
            tokio::time::timeout_at(connect_deadline, nuo_host::ipc::connect(&endpoint)).await
    {
        let (sink, source) = native_framed_split(stream);
        return finish_control_with_budgets((sink, source), request, ready::INIT_HARD_CAP, timeout)
            .await;
    }
    let url = format!("ws://127.0.0.1:{}/", info.port);
    let (sink, source) = tokio::time::timeout_at(
        connect_deadline,
        connect_ws_wire(
            &url,
            info.token.as_deref(),
            netune::WsSessionConfig::default().with_ping_interval(Duration::ZERO),
        ),
    )
    .await
    .map_err(|_| "timed out connecting control channel to server".to_string())??;
    finish_control_with_budgets((sink, source), request, ready::INIT_HARD_CAP, timeout).await
}

#[cfg(test)]
pub(super) async fn finish_control(
    parts: (BoxWireSink, BoxWireStream),
    request: ControlRequest,
    timeout: Duration,
) -> Result<ControlOutcome, String> {
    finish_control_with_budgets(parts, request, timeout, timeout).await
}

async fn finish_control_with_budgets(
    parts: (BoxWireSink, BoxWireStream),
    request: ControlRequest,
    init_cap: Duration,
    reply_timeout: Duration,
) -> Result<ControlOutcome, String> {
    let (mut wire_sink, mut wire_source) = parts;
    // Wait for `ServerHello`; if the server is still initializing and the verb
    // requires a ready server, wait via the shared progress-aware watchdog
    // before applying the verb's reply timeout.
    let needs_ready = !matches!(request, ControlRequest::GetServerEndpoints);
    let mut server_phase =
        super::attach::exchange_hello(&mut wire_sink, &mut wire_source, None, Default::default())
            .await
            .map_err(|e| e.message)?
            .phase;
    if needs_ready {
        if server_phase.is_initializing() {
            server_phase =
                ready::await_server_ready(&mut wire_source, server_phase, None, init_cap)
                    .await
                    .map_err(|e| e.message)?;
        }
        match &server_phase {
            ServerPhase::Failed { message, .. } => {
                return Err(format!("server startup failed: {message}"));
            }
            ServerPhase::Draining { reason } => {
                return Err(match reason {
                    Some(r) => format!("server is shutting down ({r})"),
                    None => "server is shutting down".to_string(),
                });
            }
            _ => {}
        }
    }

    let deadline = tokio::time::Instant::now() + reply_timeout;

    let request_id = 1;
    tokio::time::timeout_at(
        deadline,
        wire_sink.send(Wire::Control {
            request_id,
            request,
        }),
    )
    .await
    .map_err(|_| "timed out sending control verb to server".to_string())?
    .map_err(|e| format!("wire send control verb: {e}"))?;

    tokio::time::timeout_at(deadline, async {
        loop {
            match wire_source.next().await {
                Some(Ok(WireFrame::Wire(Wire::ControlReply {
                    request_id: reply_id,
                    ok,
                    thread_id,
                    error,
                    payload,
                    ..
                }))) if reply_id == request_id => {
                    return if ok {
                        Ok(ControlOutcome { thread_id, payload })
                    } else {
                        Err(error.unwrap_or_else(|| "control verb rejected".to_string()))
                    };
                }
                Some(Ok(WireFrame::Wire(Wire::Error { message, .. }))) => return Err(message),
                Some(Ok(WireFrame::Wire(_))) => {}
                Some(Ok(WireFrame::Undecodable { envelope, detail })) => {
                    return Err(format!(
                        "server sent a frame this client cannot decode{}: {detail}",
                        envelope
                            .map(|tag| format!(" (envelope `{tag}`)"))
                            .unwrap_or_default()
                    ));
                }
                Some(Err(e)) => return Err(format!("wire recv control reply: {e}")),
                None => return Err("server closed control connection without replying".to_string()),
            }
        }
    })
    .await
    .map_err(|_| "timed out waiting for control reply from server".to_string())?
}

/// Request a mounted action over owner IPC or an explicitly selected authenticated server.
pub async fn extension_action(
    remote: Option<&RemoteServer>,
    invocation: Option<nuo_protocol::plugin::bundle::Invocation>,
) -> Result<String, String> {
    let request = match invocation {
        None => ControlRequest::ListExtensionActions,
        Some(invocation) => ControlRequest::InvokeExtension { invocation },
    };
    extension_request(remote, request).await
}

pub async fn owner_extension(request: ControlRequest) -> Result<String, String> {
    extension_request(None, request).await
}

/// Sensitive owner operations must never fall back to a TCP listener.
pub(super) async fn owner_channel(
    timeout: Duration,
) -> Result<(BoxWireSink, BoxWireStream), String> {
    // The IPC connect below is the liveness check. General discovery could
    // probe the TCP port even when this operation cannot use that transport.
    let info = tokio::task::spawn_blocking(nuo_host::discovery::read_live_record)
        .await
        .ok()
        .flatten()
        .ok_or("no running local server")?;
    let endpoint = info.local_endpoint.as_ref().ok_or("local IPC required")?;
    let stream = tokio::time::timeout(timeout, nuo_host::ipc::connect(endpoint))
        .await
        .map_err(|_| "IPC connection timed out")?
        .map_err(|e| e.to_string())?;
    Ok(native_framed_split(stream))
}

async fn extension_request(
    remote: Option<&RemoteServer>,
    request: ControlRequest,
) -> Result<String, String> {
    let timeout = Duration::from_secs(10);
    let (sink, source) = if let Some(remote) = remote {
        ClientTarget::Remote(remote.clone())
            .dial()
            .await
            .map_err(|_| "remote connection failed")?
    } else {
        owner_channel(timeout).await?
    };
    finish_control_with_budgets((sink, source), request, ready::INIT_HARD_CAP, timeout)
        .await?
        .payload
        .ok_or_else(|| "missing control reply".into())
}

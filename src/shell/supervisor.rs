//! In-process connection supervisor for single-lifetime TUI sessions
//! ( `[INV-SRVPHASE-02]`, `[INV-SRVPHASE-04]`).
//!
//! Owns the transport lifecycle (`Discover/Activate -> Hello -> ServerHello ->
//! connection handoff -> Reconnect backoff`) in one background task while
//! keeping `App` alive across link drops and server restarts without tearing
//! down tabs, scroll state, or unsent drafts. It spawns no translator: a
//! freshly established connection's inbound streams are handed to the event
//! loop, which owns all translation state and applies every frame in place.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

use crate::shell::app::state::ClientLinkPhase;
use crate::shell::client;
use crate::shell::event_loop::{AppMutation, UiRuntime, link::LinkInputs};
use crate::shell::runner::{RELINK_STABILITY_WINDOW, relink_delay_ms, relink_max_attempts};

pub(crate) struct SupervisorConfig {
    pub remote: Option<String>,
    pub token: Option<String>,
    pub explicit_port: Option<u16>,
    pub runtime: UiRuntime,
    pub should_quit: Arc<AtomicBool>,
    pub cancel: CancellationToken,
    pub reconnect_notify: Arc<Notify>,
    pub resolved_target: Arc<Mutex<Option<client::ClientTarget>>>,
}

async fn emit(runtime: &UiRuntime, mutation: AppMutation) {
    runtime.mutations.send(mutation).await;
    runtime.dirty.store(true, Ordering::SeqCst);
    runtime.dirty_notify.notify_one();
}

/// Hand a freshly established connection's inbound streams to the event loop.
/// Queued after `LinkEstablished` on the same FIFO inbox, so the loop always
/// installs `req_tx` before it can read the first frame (`[INV-SRVPHASE-09]`).
async fn hand_off(runtime: &UiRuntime, inputs: LinkInputs) {
    runtime.mutations.handoff(inputs).await;
    runtime.dirty.store(true, Ordering::SeqCst);
    runtime.dirty_notify.notify_one();
}

async fn resolve_target(
    remote: &Option<String>,
    token: &Option<String>,
    explicit_port: Option<u16>,
    cancel: &CancellationToken,
) -> Result<client::ClientTarget, String> {
    if let Some(addr) = remote {
        let remote_server = client::parse_remote(addr, token.clone())?;
        return Ok(client::ClientTarget::Remote(remote_server));
    }
    let info = tokio::select! {
        res = client::ensure_server(explicit_port) => res?,
        _ = cancel.cancelled() => return Err("cancelled while resolving Nuo server".to_string()),
    };

    Ok(client::ClientTarget::Local(info))
}

pub(crate) fn spawn_connection_supervisor(config: SupervisorConfig) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let SupervisorConfig {
            remote,
            token,
            explicit_port,
            runtime,
            should_quit,
            cancel,
            reconnect_notify,
            resolved_target,
        } = config;

        let initial_label = if let Some(ref addr) = remote {
            format!("Connecting to {addr}…")
        } else {
            "Connecting to Nuo server…".to_string()
        };
        emit(
            &runtime,
            AppMutation::LinkPhase(ClientLinkPhase::Connecting {
                label: initial_label,
            }),
        )
        .await;

        let mut target_server = match resolve_target(&remote, &token, explicit_port, &cancel).await
        {
            Ok(target) => {
                *resolved_target.lock().unwrap_or_else(|e| e.into_inner()) = Some(target.clone());
                target
            }
            Err(message) => {
                if !cancel.is_cancelled() {
                    emit(
                        &runtime,
                        AppMutation::LinkPhase(ClientLinkPhase::Failed { message }),
                    )
                    .await;
                }
                return;
            }
        };

        let mut ever_connected = false;
        let mut consecutive_relinks: u32 = 0;

        loop {
            if should_quit.load(Ordering::SeqCst) || cancel.is_cancelled() {
                return;
            }

            let endpoint = target_server.endpoint_display();
            if !ever_connected {
                emit(
                    &runtime,
                    AppMutation::LinkPhase(ClientLinkPhase::Connecting {
                        label: format!("Connecting to {endpoint}…"),
                    }),
                )
                .await;
            }

            let monitor = nuo_protocol::MonitorAction {
                watch: true,
                include_idle: true,
            };
            let connect_res = tokio::select! {
                res = target_server.connect_server(Some(monitor)) => res,
                _ = cancel.cancelled() => return,
            };

            match connect_res {
                Ok(link) => {
                    ever_connected = true;
                    let connected_at = Instant::now();
                    let crate::shell::client::ServerLink {
                        hello,
                        req_tx,
                        resp_rx,
                        monitor_rx,
                        link_event_rx,
                        closed_rx,
                        link_lost,
                    } = link;
                    let server_id = hello.server_id.clone();
                    let server_version = hello.version.clone();
                    let server_protocol = hello.protocol;
                    let server_phase = hello.phase.clone();
                    let persistence_health = hello.persistence_health.clone();

                    // `[INV-SRVPHASE-09]`: `LinkEstablished` is queued on the
                    // FIFO inbox BEFORE the connection handoff, so a
                    // pre-buffered `MonitorEvent::Snapshot` or fast server
                    // frame can never overtake `req_tx` installation — the
                    // loop drains the inbox completely before it polls the
                    // handed-off streams.
                    emit(
                        &runtime,
                        AppMutation::LinkEstablished {
                            server_id,
                            server_version,
                            server_protocol,
                            server_phase,
                            persistence_health,
                            req_tx,
                        },
                    )
                    .await;
                    hand_off(
                        &runtime,
                        LinkInputs {
                            resp_rx,
                            monitor_rx,
                            link_event_rx: Some(link_event_rx),
                            link_lost,
                        },
                    )
                    .await;

                    let closed_reason = tokio::select! {
                        res = closed_rx => res.unwrap_or(Some(client::LinkLoss::Transport(
                            "server connection closed".to_string(),
                        ))),
                        _ = reconnect_notify.notified() => Some(client::LinkLoss::Transport(
                            "outbox channel closed".to_string(),
                        )),
                        _ = cancel.cancelled() => return,
                    };

                    if should_quit.load(Ordering::SeqCst) || cancel.is_cancelled() {
                        return;
                    }
                    // Explicit server-instructed `AgentResponse::Exit` (e.g., `/exit`).
                    if closed_reason.is_none() {
                        return;
                    }
                    if connected_at.elapsed() >= RELINK_STABILITY_WINDOW {
                        consecutive_relinks = 0;
                    }
                }
                Err(error) => {
                    if !ever_connected && !error.is_transport_failure() {
                        emit(
                            &runtime,
                            AppMutation::LinkPhase(ClientLinkPhase::Failed {
                                message: error.message,
                            }),
                        )
                        .await;
                        return;
                    }
                    tracing::warn!(
                        endpoint = %endpoint,
                        %error,
                        "connection supervisor: dial failed; entering backoff"
                    );
                }
            }

            let (is_remote, max_attempts) = relink_max_attempts(&target_server);
            consecutive_relinks += 1;
            let Some(delay_ms) = relink_delay_ms(is_remote, consecutive_relinks, |span| {
                fastrand::u64(0..=span)
            }) else {
                emit(
                    &runtime,
                    AppMutation::LinkPhase(ClientLinkPhase::Failed {
                        message: format!(
                            "server connection to {endpoint} lost; gave up after {max_attempts} attempts"
                        ),
                    }),
                )
                .await;
                return;
            };

            emit(
                &runtime,
                AppMutation::LinkPhase(ClientLinkPhase::Reconnecting {
                    endpoint: endpoint.clone(),
                    attempt: consecutive_relinks,
                    max_attempts,
                    delay_ms: Some(delay_ms),
                }),
            )
            .await;

            tokio::select! {
                _ = tokio::time::sleep(Duration::from_millis(delay_ms)) => {}
                _ = cancel.cancelled() => return,
            }

            if !is_remote {
                match resolve_target(&None, &None, explicit_port, &cancel).await {
                    Ok(fresh) => {
                        *resolved_target.lock().unwrap_or_else(|e| e.into_inner()) =
                            Some(fresh.clone());
                        target_server = fresh;
                    }
                    Err(error) => {
                        tracing::warn!(%error, "connection supervisor: local re-discovery failed");
                    }
                }
            }
        }
    })
}

//! Loop-owned translation state for the current connection.
//!
//! One connection owns three inbound streams (`resp_rx`, `monitor_rx`,
//! `link_event_rx`) plus the reader's `link_lost` marker. The supervisor — or,
//! on the unsupervised attach path, the launcher — hands them to the event
//! loop over the ordered inbox, and the loop translates every frame in place:
//! the [`crate::shell::event_loop::translators`] state machines are
//! synchronous and append to an outbox that is applied in the same pass.
//!
//! Per-connection state (`TranslatorState`, the monitor row cache) is reset on
//! every handoff, exactly as the old per-connection translator tasks were
//! created fresh on every (re)connect. The handoff also *sweeps* the old
//! connection first (buffered frames translated and applied, recorded
//! transport failure disclosed) so reconnect ordering is deterministic even
//! when the supervisor re-dials with zero backoff.

use std::sync::Arc;

use tokio::sync::mpsc;

use nuo_protocol::{AgentResponse, MonitorEvent};

use crate::shell::client::{self, LinkLostMarker};
use crate::shell::{App, is_coalescible_stream_update};

use super::apply::apply_all;
use super::mutations::AppMutation;
use super::translators::{
    MonitorFold, TranslateFacts, TranslatorInit, TranslatorState, translate_link_event,
};

/// The inbound streams of one live connection, handed to the loop as one
/// FIFO-ordered unit so the `req_tx` installed by `LinkEstablished` is always
/// in place before the first frame can be read ( `[INV-SRVPHASE-09]`).
pub(crate) struct LinkInputs {
    pub(crate) resp_rx: mpsc::Receiver<AgentResponse>,
    pub(crate) monitor_rx: mpsc::Receiver<MonitorEvent>,
    /// The unified link also carries structured refusal/pick events; the
    /// unsupervised attach path has no such stream.
    pub(crate) link_event_rx: Option<mpsc::Receiver<client::LinkEvent>>,
    pub(crate) link_lost: LinkLostMarker,
}

/// What woke the loop from [`LinkTranslation::wait_one`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LinkWake {
    /// A coalescible stream delta was translated and applied: the loop may
    /// keep consuming the stream inside the current paint budget instead of
    /// running a frame pass per delta.
    Stream,
    /// Anything else — a non-stream response, a monitor/link-event frame, or a
    /// closed stream. The frame pass must re-run.
    Frame,
}

/// The event loop's translation state for the current connection.
pub(crate) struct LinkTranslation {
    tui_config: Arc<nuo_view::tui_config::TuiConfig>,
    translator: TranslatorState,
    monitor: MonitorFold,
    /// `None` while no connection is attached (or after the stream closed).
    /// Polled directly by the loop's `wait_one`.
    resp_rx: Option<mpsc::Receiver<AgentResponse>>,
    monitor_rx: Option<mpsc::Receiver<MonitorEvent>>,
    link_event_rx: Option<mpsc::Receiver<client::LinkEvent>>,
    link_lost: LinkLostMarker,
}

fn empty_link_lost() -> LinkLostMarker {
    Arc::new(std::sync::Mutex::new(None))
}

/// Await the next item of an optional receiver; pend forever when no
/// connection is attached so `select!` can include the branch unconditionally.
async fn recv_or_pending<T>(rx: &mut Option<mpsc::Receiver<T>>) -> Option<T> {
    match rx {
        Some(rx) => rx.recv().await,
        None => std::future::pending().await,
    }
}

/// Whether any resident thread is live: the aggregate liveness hint the
/// stream-coalescing policy reads. Computed from `App` on the spot — the loop
/// owns `App`, so this is never a frame-stale mirror.
fn any_responding(app: &App) -> bool {
    app.threads.any_responding() || !app.session.running_sessions.is_empty()
}

impl LinkTranslation {
    /// A loop with no connection attached yet (the supervised start).
    pub(crate) fn detached(tui_config: Arc<nuo_view::tui_config::TuiConfig>) -> Self {
        Self {
            translator: TranslatorState::new(tui_config.clone(), TranslatorInit::default()),
            monitor: MonitorFold::default(),
            resp_rx: None,
            monitor_rx: None,
            link_event_rx: None,
            link_lost: empty_link_lost(),
            tui_config,
        }
    }

    /// A loop starting with a live connection (the unsupervised attach path).
    pub(crate) fn attached(
        tui_config: Arc<nuo_view::tui_config::TuiConfig>,
        init: TranslatorInit,
        inputs: LinkInputs,
    ) -> Self {
        let mut link = Self::detached(tui_config);
        link.reset_connection(init);
        link.install_inputs(inputs);
        link
    }

    /// Install a freshly established connection (supervisor handoff).
    ///
    /// The old connection is swept first: whatever it still had queued is
    /// translated and applied, and its recorded transport failure (if any) is
    /// disclosed. Then every per-connection fact is reset and the new streams
    /// take over. Because the loop drains its inbox completely before it polls
    /// the streams, `LinkEstablished` is always applied before the first frame
    /// of this connection can be read ( `[INV-SRVPHASE-09]`).
    ///
    /// Returns whether `App` changed.
    pub(crate) fn install(&mut self, app: &mut App, inputs: LinkInputs) -> bool {
        let mut changed = self.drain_pending(app);
        changed |= self.disclose_link_loss(app);
        self.reset_connection(TranslatorInit::default());
        self.install_inputs(inputs);
        changed
    }

    fn reset_connection(&mut self, init: TranslatorInit) {
        self.translator = TranslatorState::new(self.tui_config.clone(), init);
        self.monitor = MonitorFold::default();
        self.link_lost = empty_link_lost();
    }

    fn install_inputs(&mut self, inputs: LinkInputs) {
        self.resp_rx = Some(inputs.resp_rx);
        self.monitor_rx = Some(inputs.monitor_rx);
        self.link_event_rx = inputs.link_event_rx;
        self.link_lost = inputs.link_lost;
    }

    /// Take the reader's recorded transport failure, if any, and disclose it.
    /// A clean close recorded nothing: it is a server instruction (`Exit`
    /// already delivered that) and inventing a fault would contradict it.
    fn disclose_link_loss(&mut self, app: &mut App) -> bool {
        let loss = self
            .link_lost
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        match loss {
            Some(loss) => apply_all(app, [AppMutation::LinkLost { loss }]),
            None => false,
        }
    }

    /// Translate one response frame and apply its mutations in the same pass.
    fn on_response(&mut self, app: &mut App, resp: AgentResponse) -> bool {
        let out = {
            let facts = TranslateFacts {
                viewed_session_id: &app.session.live_session_id,
                awaiting_oauth_add: app.provider_editor.awaiting_oauth_add,
            };
            self.translator.handle(resp, &facts);
            self.translator.take_outbox()
        };
        apply_all(app, out)
    }

    /// Fold one monitor frame and apply its mutations in the same pass.
    fn on_monitor(&mut self, app: &mut App, event: MonitorEvent) -> bool {
        let mut out = Vec::new();
        self.monitor.handle(event, &mut out);
        apply_all(app, out)
    }

    /// Translate one structured link event and apply it in the same pass.
    fn on_link_event(&mut self, app: &mut App, event: client::LinkEvent) -> bool {
        apply_all(app, [translate_link_event(event)])
    }

    /// The response stream ended: release the receiver and disclose a recorded
    /// transport failure.
    fn on_response_closed(&mut self, app: &mut App) -> bool {
        self.resp_rx = None;
        self.disclose_link_loss(app)
    }

    /// Wait for one inbound item on any of the connection's streams, translate
    /// it, apply its mutations and report what woke the loop. Pends forever
    /// while no connection is attached.
    pub(crate) async fn wait_one(&mut self, app: &mut App) -> LinkWake {
        tokio::select! {
            res = recv_or_pending(&mut self.resp_rx) => match res {
                Some(resp) => {
                    let coalescible =
                        is_coalescible_stream_update(&resp) && any_responding(app);
                    self.on_response(app, resp);
                    if coalescible { LinkWake::Stream } else { LinkWake::Frame }
                }
                None => {
                    self.on_response_closed(app);
                    LinkWake::Frame
                }
            },
            res = recv_or_pending(&mut self.monitor_rx) => {
                match res {
                    Some(event) => {
                        self.on_monitor(app, event);
                    }
                    None => self.monitor_rx = None,
                }
                LinkWake::Frame
            }
            res = recv_or_pending(&mut self.link_event_rx) => {
                match res {
                    Some(event) => {
                        self.on_link_event(app, event);
                    }
                    None => self.link_event_rx = None,
                }
                LinkWake::Frame
            }
        }
    }

    /// Translate and apply everything currently queued on the connection's
    /// streams without waiting. Returns whether `App` changed.
    pub(crate) fn drain_pending(&mut self, app: &mut App) -> bool {
        let mut changed = false;
        if let Some(mut rx) = self.resp_rx.take() {
            loop {
                match rx.try_recv() {
                    Ok(resp) => changed |= self.on_response(app, resp),
                    Err(mpsc::error::TryRecvError::Empty) => {
                        self.resp_rx = Some(rx);
                        break;
                    }
                    Err(mpsc::error::TryRecvError::Disconnected) => {
                        changed |= self.on_response_closed(app);
                        break;
                    }
                }
            }
        }
        if let Some(mut rx) = self.monitor_rx.take() {
            loop {
                match rx.try_recv() {
                    Ok(event) => changed |= self.on_monitor(app, event),
                    Err(mpsc::error::TryRecvError::Empty) => {
                        self.monitor_rx = Some(rx);
                        break;
                    }
                    Err(mpsc::error::TryRecvError::Disconnected) => {
                        self.monitor_rx = None;
                        break;
                    }
                }
            }
        }
        if let Some(mut rx) = self.link_event_rx.take() {
            loop {
                match rx.try_recv() {
                    Ok(event) => changed |= self.on_link_event(app, event),
                    Err(mpsc::error::TryRecvError::Empty) => {
                        self.link_event_rx = Some(rx);
                        break;
                    }
                    Err(mpsc::error::TryRecvError::Disconnected) => {
                        self.link_event_rx = None;
                        break;
                    }
                }
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::client::LinkLoss;
    use nuo_protocol::{ContextTokenSnapshot, ContextTokenSource, RoundEvent, RoundScope};

    fn tui_config() -> Arc<nuo_view::tui_config::TuiConfig> {
        Arc::new(nuo_view::tui_config::TuiConfig::default())
    }

    fn app() -> App {
        crate::shell::tests::new_app_for_relay_tests()
    }

    /// One live connection: the loop's inputs plus the sending ends the test
    /// uses to inject frames. `_monitor_tx` is returned so the monitor stream
    /// stays open for the lifetime of the binding.
    fn wire(
        loss: Option<LinkLoss>,
    ) -> (
        LinkInputs,
        mpsc::Sender<AgentResponse>,
        mpsc::Sender<MonitorEvent>,
    ) {
        let (resp_tx, resp_rx) = mpsc::channel(8);
        let (monitor_tx, monitor_rx) = mpsc::channel(8);
        (
            LinkInputs {
                resp_rx,
                monitor_rx,
                link_event_rx: None,
                link_lost: Arc::new(std::sync::Mutex::new(loss)),
            },
            resp_tx,
            monitor_tx,
        )
    }

    fn session_round(thread_id: &str, event: RoundEvent) -> AgentResponse {
        AgentResponse::Round {
            thread_id: thread_id.to_string(),
            scope: RoundScope::Session { event },
        }
    }

    fn tokens() -> ContextTokenSnapshot {
        ContextTokenSnapshot::new(7, ContextTokenSource::Api)
    }

    #[tokio::test]
    async fn a_handoff_sweeps_the_old_stream_and_discloses_its_loss() {
        let mut app = app();
        let mut link = LinkTranslation::detached(tui_config());
        let (old_inputs, old_resp_tx, _old_monitor_tx) =
            wire(Some(LinkLoss::Transport("reset by peer".to_string())));
        assert!(!link.install(&mut app, old_inputs));

        // The old connection buffered one frame and then died.
        old_resp_tx
            .send(AgentResponse::OpenTreePanel)
            .await
            .unwrap();
        assert!(!app.link.open_tree_signal);

        let (fresh_inputs, _fresh_resp_tx, _fresh_monitor_tx) = wire(None);
        link.install(&mut app, fresh_inputs);

        assert!(
            app.link.open_tree_signal,
            "the old stream's buffered frame is applied before the swap"
        );
        assert!(
            app.link.relink_requested,
            "the old link's recorded transport failure is disclosed before the new link is read"
        );
        assert!(
            link.resp_rx.is_some(),
            "the fresh connection's streams are installed"
        );
    }

    #[tokio::test]
    async fn a_closed_stream_discloses_a_recorded_transport_failure_once() {
        let mut app = app();
        let mut link = LinkTranslation::detached(tui_config());
        let (inputs, resp_tx, _monitor_tx) = wire(Some(LinkLoss::Transport("gone".to_string())));
        link.install(&mut app, inputs);
        let before = app.link.relink_requested;
        drop(resp_tx);

        assert_eq!(link.wait_one(&mut app).await, LinkWake::Frame);
        assert!(
            app.link.relink_requested,
            "a recorded transport failure is a fault, disclosed on stream end"
        );
        assert!(link.resp_rx.is_none(), "the closed stream is released");

        // Nothing more to drain and no repeated disclosure.
        app.link.relink_requested = before;
        assert!(!link.drain_pending(&mut app));
        assert_eq!(app.link.relink_requested, before);
    }

    #[tokio::test]
    async fn a_clean_close_is_not_a_fault() {
        let mut app = app();
        let mut link = LinkTranslation::detached(tui_config());
        let (inputs, resp_tx, _monitor_tx) = wire(None);
        link.install(&mut app, inputs);
        let before = app.link.relink_requested;
        drop(resp_tx);

        assert_eq!(link.wait_one(&mut app).await, LinkWake::Frame);
        assert_eq!(
            app.link.relink_requested, before,
            "a clean close is a server instruction, not a fault"
        );
        assert!(link.resp_rx.is_none());
    }

    #[tokio::test]
    async fn a_reinstall_resets_per_connection_translation_state() {
        let mut app = app();
        let mut link = LinkTranslation::detached(tui_config());
        let (inputs, resp_tx, _monitor_tx) = wire(None);
        link.install(&mut app, inputs);

        // Retire `old` on this connection: its trailing frames are dropped.
        resp_tx
            .send(AgentResponse::ConversationCleared {
                previous_id: "old".to_string(),
                thread_id: "new".to_string(),
            })
            .await
            .unwrap();
        resp_tx
            .send(session_round("old", RoundEvent::ContextTokens(tokens())))
            .await
            .unwrap();
        link.drain_pending(&mut app);
        assert!(
            !app.telemetry.context_tokens_by_session.contains_key("old"),
            "a retired generation's trailing frames are dropped"
        );

        // A fresh connection starts with empty per-connection state, so the
        // same thread id is live again.
        let (fresh_inputs, fresh_resp_tx, _fresh_monitor_tx) = wire(None);
        link.install(&mut app, fresh_inputs);
        fresh_resp_tx
            .send(session_round("old", RoundEvent::ContextTokens(tokens())))
            .await
            .unwrap();
        link.drain_pending(&mut app);
        assert!(
            app.telemetry.context_tokens_by_session.contains_key("old"),
            "a reconnect resets the retired-generation set"
        );
    }

    #[tokio::test]
    async fn a_stream_delta_is_coalescible_only_while_a_thread_is_live() {
        let mut app = app();
        app.session.running_sessions.insert("t1".to_string());
        let mut link = LinkTranslation::detached(tui_config());
        let (inputs, resp_tx, _monitor_tx) = wire(None);
        link.install(&mut app, inputs);

        resp_tx
            .send(session_round(
                "t1",
                RoundEvent::StreamDelta("tok".to_string()),
            ))
            .await
            .unwrap();
        assert_eq!(link.wait_one(&mut app).await, LinkWake::Stream);

        resp_tx
            .send(session_round(
                "t1",
                RoundEvent::SteerUnavailable {
                    input_id: "i".to_string(),
                },
            ))
            .await
            .unwrap();
        assert_eq!(
            link.wait_one(&mut app).await,
            LinkWake::Frame,
            "a non-stream frame always ends the wait"
        );
    }
}

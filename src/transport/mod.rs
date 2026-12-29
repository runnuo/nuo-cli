//! Client transport, server connection, lifecycle discovery, and control channel for Nuo.

// Child modules share this module's vocabulary through `use super::*`.

use std::io;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use std::time::Duration;

use futures::{Sink, SinkExt, Stream, StreamExt};
use nuo_protocol::{AgentRequest, AgentResponse, MonitorAction};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::mpsc;
use tokio_util::codec::Framed;

use nuo_host::discovery;
use nuo_protocol::human_request::HumanChannelPosture;
use nuo_protocol::wire::{NativeWireCodec, ServerPhase, Wire, WireFrame};
pub use nuo_protocol::{ControlRequest, ThreadInitOptions, ThreadTarget, discovery::Discovery};
type BoxWireSink = Pin<Box<dyn Sink<Wire, Error = io::Error> + Send>>;
type BoxWireStream = Pin<Box<dyn Stream<Item = Result<WireFrame, io::Error>> + Send>>;

fn native_framed_split<T>(stream: T) -> (BoxWireSink, BoxWireStream)
where
    T: AsyncRead + AsyncWrite + Send + 'static,
{
    let framed = Framed::new(stream, NativeWireCodec);
    let (sink, stream) = framed.split();
    (Box::pin(sink), Box::pin(stream))
}

/// Dial a Nuo server over WebSocket using `netune`'s owned client codec and
/// `WsSession` heartbeat liveness ( `[INV-RESILIENCE-03]`).
///
/// Long-lived channels (`attach`, `remote`, `monitor`) pass
/// [`netune::WsSessionConfig::default`] (20 s Ping / 10 s Pong deadline);
/// one-shot control verbs disable client pings and rely on their outer reply
/// timeout.
pub(super) async fn connect_ws_wire(
    url: &str,
    token: Option<&str>,
    heartbeat: netune::WsSessionConfig,
) -> Result<(BoxWireSink, BoxWireStream), String> {
    Ok(ws_session_split(
        nuo_host::websocket::dial(url, token, heartbeat).await?,
    ))
}

/// One owner drives the heartbeat and socket. Bound both directions so a
/// stalled consumer cannot accumulate an unlimited number of Wire frames.
pub(super) fn ws_session_split<S>(mut session: netune::WsSession<S>) -> (BoxWireSink, BoxWireStream)
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (out_tx, mut out_rx) = futures::channel::mpsc::channel::<Wire>(32);
    let (in_tx, in_rx) = mpsc::channel(32);
    tokio::spawn(async move {
        loop {
            let frame = tokio::select! {
                _=in_tx.closed()=>break,
                outbound=out_rx.next()=>{
                    let Some(wire)=outbound else{break};
                    match serde_json::to_string(&wire){
                        Ok(json)=>match tokio::time::timeout(Duration::from_secs(10),session.send_text(json)).await{
                            Ok(Ok(()))=>continue,
                            Ok(Err(e))=>Err(io::Error::new(io::ErrorKind::ConnectionReset,e.to_string())),
                            Err(_)=>Err(io::ErrorKind::TimedOut.into()),
                        },
                        Err(e)=>Err(io::Error::new(io::ErrorKind::InvalidData,e)),
                    }
                }
                inbound=session.next()=>match inbound{
                    Ok(Some(netune::WsMessage::Text(text)))=>Ok(nuo_protocol::wire::decode_wire_payload(text.as_bytes())),
                    Ok(Some(netune::WsMessage::Binary(bin)))=>Ok(nuo_protocol::wire::decode_wire_payload(&bin)),
                    Ok(Some(netune::WsMessage::Close(_)))|Ok(None)=>break,
                    Ok(Some(_))=>continue,
                    Err(e)=>Err(io::Error::new(io::ErrorKind::ConnectionReset,e.to_string())),
                }
            };
            let failed = frame.is_err();
            if in_tx.send(frame).await.is_err() || failed {
                break;
            }
        }
        let _ = tokio::time::timeout(
            Duration::from_secs(1),
            session.close(netune::CloseCode::NORMAL, ""),
        )
        .await;
    });
    let sink =
        out_tx.sink_map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "WebSocket closed"));
    let stream = futures::stream::unfold(in_rx, |mut rx| async move {
        rx.recv().await.map(|item| (item, rx))
    });
    (Box::pin(sink), Box::pin(stream))
}

mod attach;
pub mod computer;
mod control;
mod lifecycle;

mod ready;
mod remote;
pub mod voice;

#[cfg(test)]
mod tests;

pub use attach::{
    AttachError, ClientOutbound, Handshake, LinkEvent, LinkLoss, LinkLostMarker, ServerHelloInfo,
    ServerLink, send_control_over_link,
};
use attach::{AttachResult, ServerLinkResult};
pub use control::{ControlOutcome, extension_action, owner_extension};

pub use lifecycle::{
    ServerDiagnostics, diagnose_server, discover, ensure_server, is_process_alive, list_threads,
    purge_threads, stop_threads,
};
pub use ready::format_init_phase;
pub use remote::{ClientTarget, RemoteServer, parse_remote};

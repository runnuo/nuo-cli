//! Inspect a specific server without activation, a thread or a control request.
use crate::cli::Probe;
use nuo::transport::{ClientTarget, RemoteServer};
use nuo_protocol::{PersistenceHealth, ServerPhase};

use std::time::{Duration, Instant};

pub async fn run(
    kind: Probe,
    remote: Option<RemoteServer>,
    json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let target = match remote {
        Some(remote) => ClientTarget::Remote(remote),
        None => match nuo::transport::discover().await {
            Some(info) => ClientTarget::Local(info),
            None => return failure(json, "not_running", "no running local server discovered"),
        },
    };
    let start = Instant::now();
    let link =
        match tokio::time::timeout(Duration::from_secs(12), target.connect_server(None)).await {
            Err(_) => return failure(json, "timeout", "server handshake timed out"),
            Ok(Err(e)) => {
                // Avoid reflecting arbitrary text from a remote peer (including credentials).
                if matches!(target, ClientTarget::Remote(_)) {
                    if e.code() == Some(nuo_protocol::ERR_PROTOCOL_MISMATCH) {
                        return failure(json, "protocol_mismatch", "incompatible remote protocol");
                    }
                    return failure(
                        json,
                        "connection_failed",
                        "remote handshake failed; check address, TLS and authentication",
                    );
                }
                return failure(json, e.code().unwrap_or("connection_failed"), &e.message);
            }
            Ok(Ok(link)) => link,
        };
    let hello = link.hello;
    let elapsed = start.elapsed().as_secs_f64() * 1000.0;
    let compatible = nuo_protocol::protocol_accepts(hello.protocol);
    let ready = matches!(hello.phase, ServerPhase::Ready);
    // The writer reports transitions. A writer that has never degraded
    // omits its health, just as it does in the monitor snapshot.
    let storage = hello
        .persistence_health
        .unwrap_or(PersistenceHealth::Healthy);
    let healthy = matches!(storage, PersistenceHealth::Healthy);
    let ok = compatible && (kind != Probe::Check || (ready && healthy));
    let endpoint = match &target {
        ClientTarget::Remote(r) => r.endpoint_display(),
        ClientTarget::Local(i) => format!("local (pid {})", i.pid),
    };
    if json {
        println!(
            "{}",
            serde_json::json!({
                "ok":ok, "endpoint":endpoint, "handshake_ms":elapsed, "server_id":hello.server_id,
                "version":hello.version, "protocol":hello.protocol, "compatible":compatible,
                "started_at":hello.started_at, "phase":hello.phase, "persistence_health": storage
            })
        );
    } else {
        println!("{endpoint}  handshake {elapsed:.2} ms");
        if kind != Probe::Ping {
            println!(
                "Server {}\nBuild {}\nProtocol {}\nPhase {:?}\nStorage {:?}",
                hello.server_id, hello.version, hello.protocol, hello.phase, storage
            );
        }
    }
    if !compatible {
        return Err("incompatible server protocol".into());
    }
    if !ok {
        return Err("server is not ready or storage is unhealthy".into());
    }
    Ok(())
}

fn failure(json: bool, code: &str, message: &str) -> Result<(), Box<dyn std::error::Error>> {
    if json {
        println!(
            "{}",
            serde_json::json!({"ok":false,"code":code,"error":message})
        );
    }
    Err(message.to_owned().into())
}

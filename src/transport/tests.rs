//! Transport tests: discovery, server lifecycle, attach, control, and rows.

use super::*;
use nuo_protocol::{MonitorEvent, PROTOCOL_VERSION};

use super::attach::finish_server_hello;
use super::attach::{AttachError, Handshake, finish_handshake_with_project};
use super::control::finish_control;
use super::lifecycle::{CONTROL_REPLY_TIMEOUT, discover, discover_at};

/// Control plane: an unmodelled frame must produce a *diagnosable
/// refusal naming the skew*, not a silent timeout.
///
/// A control connection carries exactly one verb and one reply, so unlike
/// the attach path there is nothing to keep reading for: the correct
/// behaviour is to fail — but the failure must say what actually happened.
/// Before the frame surfaced as `Err`, which this path reported as
/// `wire recv during control: ...`, telling an operator nothing about a
/// version skew and inviting them to go hunting for a network fault.
#[tokio::test]
async fn an_unmodelled_frame_on_the_control_plane_names_the_skew() {
    let (client_side, server_side) = tokio::io::duplex(65536);
    // No handshake reply: the skewed frame arrives in place of the reply,
    // which is exactly what a peer one revision ahead would send if the
    // verb itself were renamed.
    tokio::spawn(drifted_peer(server_side, Vec::new()));

    let (sink, source) = crate::transport::native_framed_split(client_side);
    let error = finish_control(
        (sink, source),
        ControlRequest::GetServerEndpoints,
        CONTROL_REPLY_TIMEOUT,
    )
    .await
    .expect_err("a control connection cannot decode this verb's reply");

    assert!(
        error.contains("cannot decode"),
        "the refusal must say the frame was unreadable rather than \
         reporting a transport fault, got: {error}"
    );
    assert!(
        error.contains("Response"),
        "the refusal must name the envelope direction, so an operator can \
         tell which side drifted, got: {error}"
    );
}

/// Monitor plane: an unmodelled frame must be **skipped**, not
/// treated as the end of the stream.
///
/// The monitor stream is long-lived — `nuo status --watch` and the dashboard
/// sit on it — so ending it on one unknown frame would silently blank a live
/// surface. The event *after* the skew must still arrive, which is the
/// assertion that proves the reader kept going instead of breaking.
#[tokio::test]
async fn an_unmodelled_frame_on_the_monitor_plane_is_skipped_not_fatal() {
    use tokio::io::AsyncWriteExt;

    let (client_side, mut server_side) = tokio::io::duplex(65536);

    // Handshake: ServerHello with the monitor snapshot as the first frame.
    let hello_reply = Wire::ServerHello {
        server_id: "srv-monitor-test".to_string(),
        protocol: PROTOCOL_VERSION,
        version: "0.0.0-test".to_string(),
        started_at: 0,
        phase: ServerPhase::Ready,
        persistence_health: None,
        monitor: Some(nuo_protocol::monitor::MonitorSnapshot {
            server_id: "srv-monitor-test".to_string(),
            server_phase: ServerPhase::Ready,
            project_root: "/tmp/nuo-monitor-test".to_string(),
            server_started_at: 0,
            threads: Vec::new(),
            tasks: Vec::new(),
            persistence_health: None,
            storage: None,
        }),
    };
    let after = Wire::Monitor {
        event: MonitorEvent::ServerPhaseChanged(ServerPhase::Draining {
            reason: Some("test".into()),
        }),
    };

    tokio::spawn(async move {
        use tokio::io::AsyncReadExt;
        let mut prefix = [0u8; 4];
        server_side.read_exact(&mut prefix).await.unwrap();
        let len = u32::from_be_bytes(prefix) as usize;
        let mut hello = vec![0u8; len];
        server_side.read_exact(&mut hello).await.unwrap();

        let mut out = Vec::new();
        let snap = serde_json::to_vec(&hello_reply).unwrap();
        out.extend_from_slice(&(snap.len() as u32).to_be_bytes());
        out.extend_from_slice(&snap);

        // The skew, sandwiched *between* two valid events.
        const SKEWED: &[u8] = br#"{"type":"Response","response":{"NoSuchVariant":{}}}"#;
        out.extend_from_slice(&(SKEWED.len() as u32).to_be_bytes());
        out.extend_from_slice(SKEWED);

        let next = serde_json::to_vec(&after).unwrap();
        out.extend_from_slice(&(next.len() as u32).to_be_bytes());
        out.extend_from_slice(&next);

        server_side.write_all(&out).await.unwrap();
        server_side.flush().await.unwrap();
        tokio::time::sleep(Duration::from_secs(5)).await;
    });

    let (sink, source) = crate::transport::native_framed_split(client_side);
    let mut link = finish_server_hello(
        (sink, source),
        Some(MonitorAction {
            watch: true,
            include_idle: true,
        }),
    )
    .await
    .expect("the snapshot handshake succeeds");

    let rx = &mut link.monitor_rx;
    // The snapshot is the seeded first frame.
    let first = rx.recv().await.expect("snapshot arrives");
    assert!(
        matches!(first, MonitorEvent::Snapshot(_)),
        "the handshake frame must be the snapshot, got {first:?}"
    );

    // The frame after the skew proves the reader did not stop on it.
    let next = tokio::time::timeout(Duration::from_secs(3), rx.recv())
        .await
        .expect("a frame after the skew must still arrive: the stream is alive")
        .expect("the monitor channel must still be open");
    assert!(
        matches!(
            next,
            MonitorEvent::ServerPhaseChanged(ServerPhase::Draining { .. })
        ),
        "the event behind the unmodelled frame must be delivered, got {next:?}"
    );
}

/// A peer that answers the client's `Select` with whatever the caller
/// stages, then emits one frame this build cannot model — and finally stays
/// silent with the socket **open**.
///
/// Hand-framed on purpose: the skewed envelope is one no encoder in this
/// build can produce, which is the whole condition being reproduced. The
/// socket is left open so a client that mistakes the frame for a disconnect
/// fails the assertion rather than passing by accident.
///
/// `first_frames` are serialized normally (the handshake replies); the
/// skewed payload follows.
async fn drifted_peer(mut server_side: tokio::io::DuplexStream, first_frames: Vec<Wire>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    // Consume the client's `Select`.
    let mut prefix = [0u8; 4];
    server_side.read_exact(&mut prefix).await.unwrap();
    let len = u32::from_be_bytes(prefix) as usize;
    let mut select = vec![0u8; len];
    server_side.read_exact(&mut select).await.unwrap();

    let mut out = Vec::new();
    for frame in first_frames {
        let bytes = serde_json::to_vec(&frame).unwrap();
        out.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
        out.extend_from_slice(&bytes);
    }

    // The exact shape that killed the client.
    const SKEWED: &[u8] = br#"{"type":"Response","response":{"RetryResolved":{"attempt":1}}}"#;
    out.extend_from_slice(&(SKEWED.len() as u32).to_be_bytes());
    out.extend_from_slice(SKEWED);

    server_side.write_all(&out).await.unwrap();
    server_side.flush().await.unwrap();

    // Hold the connection open: a live server, not a closed socket.
    tokio::time::sleep(Duration::from_secs(5)).await;
}

/// `discover` must not park a Tokio worker.
///
/// The synchronous predecessor slept with `std::thread::sleep` while another
/// client spawned and tested liveness with blocking `connect` calls. Called
/// from inside a runtime — which is where every client-side caller lives —
/// that stalled a worker thread, and with it the render loop.
///
/// This is a *liveness-under-parking* test: the probe runs while a
/// concurrent timer must keep firing. A `discover` that blocks its thread
/// stops the single worker, so the timer misses its deadline and the test
/// fails. It would have failed against the old implementation because the
/// timer and the probe cannot both make progress on one worker otherwise.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn discover_never_parks_the_worker() {
    // Drive discovery continuously from the only worker thread. Any
    // thread-parking implementation stops the timer below from firing.
    let probe = tokio::spawn(async move {
        for _ in 0..50 {
            let _ = discover().await;
        }
    });

    let observed = tokio::time::timeout(Duration::from_secs(5), async {
        for _ in 0..10 {
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    })
    .await;

    assert!(
        observed.is_ok(),
        "the timer starved for 5 s: `discover` parked the worker thread"
    );
    probe.await.unwrap();
}

/// `[INV-ATTACH-01]` — an attach refusal must preserve the server's
/// machine-readable taxonomy on its way to the decision site.
///
/// The bug this locks: the handshake destructured `Wire::Error { message, .. }`
/// — the `..` discarding the code — so an expected outcome (`session_gone`)
/// was indistinguishable from a transport fault and the client had no branch
/// but "die".
#[test]
fn attach_refusal_preserves_code() {
    let gone = AttachError::server_refusal(
        Some(nuo_protocol::ERR_SESSION_GONE.to_string()),
        "server rejected the attach: session 'x' no longer exists",
    );
    assert_eq!(gone.code(), Some(nuo_protocol::ERR_SESSION_GONE));
    assert!(gone.is_session_gone());
    assert!(
        !gone.is_session_unresumable(),
        "the two recoveries are mutually exclusive"
    );

    let unresumable = AttachError::server_refusal(
        Some(nuo_protocol::ERR_SESSION_UNRESUMABLE.to_string()),
        "server rejected the attach: could not resume session x: boom",
    );
    assert!(unresumable.is_session_unresumable());
    assert!(
        !unresumable.is_session_gone(),
        "a resumable session must never be retired"
    );

    // A transport fault carries no taxonomy: it must stay fatal rather than
    // be mistaken for a retirement instruction.
    let transport = AttachError::transport("ws connect failed");
    assert_eq!(transport.code(), None);
    assert!(!transport.is_session_gone());
    assert!(!transport.is_session_unresumable());

    // `Display` stays human prose — a caller must never parse the code back
    // out of the rendered message.
    assert_eq!(gone.to_string(), gone.message);
    assert!(!gone.to_string().contains(nuo_protocol::ERR_SESSION_GONE));
}

/// An attach refusal's wire code round-trips through the frame the client
/// actually parses.
#[test]
fn wire_error_frame_carries_the_refusal_code() {
    let frame = Wire::Error {
        request_id: None,
        message: "session 'abc' no longer exists".to_string(),
        code: Some(nuo_protocol::ERR_SESSION_GONE.to_string()),
    };
    let json = serde_json::to_string(&frame).unwrap();
    let back: Wire = serde_json::from_str(&json).unwrap();
    match back {
        Wire::Error { code, .. } => {
            assert_eq!(code.as_deref(), Some(nuo_protocol::ERR_SESSION_GONE));
        }
        other => panic!("expected an Error frame, got {other:?}"),
    }
}

#[test]
fn remote_server_parses_the_documented_address_forms() {
    let t = |addr| RemoteServer::parse(addr, Some("tok".into())).unwrap();
    for addr in [
        "192.168.1.4:9800",
        "ws://box.lan:9800",
        "http://box.lan",
        "[2001:db8::1]:9800",
    ] {
        assert!(
            RemoteServer::parse(addr, Some("tok".into()))
                .unwrap_err()
                .contains("wss://")
        );
    }
    assert_eq!(t(":9800").host, "127.0.0.1");
    assert_eq!(t(":9800").port, 9800);
    assert_eq!(t("  wss://box.lan:9800  ").host, "box.lan");

    let wss = t("wss://tunnel.example.com");
    assert_eq!(wss.host, "tunnel.example.com");
    assert_eq!(wss.port, 443);
    assert!(wss.secure);
    assert_eq!(wss.endpoint_display(), "wss://tunnel.example.com");

    let wss_port = t("wss://tunnel.example.com:8443");
    assert_eq!(wss_port.host, "tunnel.example.com");
    assert_eq!(wss_port.port, 8443);
    assert!(wss_port.secure);
    assert_eq!(wss_port.endpoint_display(), "wss://tunnel.example.com:8443");

    let https = t("https://tunnel.example.com/ws");
    assert_eq!(https.host, "tunnel.example.com");
    assert_eq!(https.port, 443);
    assert!(https.secure);
    assert_eq!(https.url(), "wss://tunnel.example.com:443/ws");
    assert_eq!(https.endpoint_display(), "wss://tunnel.example.com/ws");
    assert!(!format!("{https:?}").contains("tok"));
    for addr in [
        "ws://:9800",
        "host:0",
        "ws://user:secret@host",
        "ws://host/?token=secret",
    ] {
        assert!(RemoteServer::parse(addr, Some("tok".into())).is_err());
    }

    let ws_def = t("ws://127.0.0.1");
    assert_eq!(ws_def.host, "127.0.0.1");
    assert_eq!(ws_def.port, 80);
    assert!(!ws_def.secure);
    assert_eq!(ws_def.endpoint_display(), "ws://127.0.0.1");

    let ipv6 = t("[::1]:9800");
    assert_eq!(ipv6.host, "[::1]");
    assert_eq!(ipv6.port, 9800);
    assert!(!ipv6.secure);
}

#[test]
fn remote_server_requires_a_port_and_a_token() {
    let err = RemoteServer::parse("box.lan", Some("tok".into())).unwrap_err();
    assert!(err.contains("not host:port"), "{err}");
    let err = RemoteServer::parse("box.lan:notaport", Some("tok".into())).unwrap_err();
    assert!(err.contains("not a port number"), "{err}");
    let err = RemoteServer::parse("box.lan:9800", None).unwrap_err();
    assert!(err.contains("bearer token"), "{err}");
    let err = RemoteServer::parse("box.lan:9800", Some(String::new())).unwrap_err();
    assert!(err.contains("bearer token"), "{err}");
}

fn record(port: u16, token: Option<String>) -> Discovery {
    Discovery {
        pid: 99999999, // Unused/dead pid
        version: env!("CARGO_PKG_VERSION").into(),
        process_birth_token: None,
        port,
        token,
        started_at: 0,
        local_endpoint: None,
        grace_secs: None,
        protocol: nuo_protocol::PROTOCOL_VERSION,
    }
}

fn dead_port() -> u16 {
    for _ in 0..10 {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        drop(l);
        if std::net::TcpStream::connect_timeout(
            &std::net::SocketAddr::from(([127, 0, 0, 1], port)),
            std::time::Duration::from_millis(5),
        )
        .is_err()
        {
            return port;
        }
    }
    1
}

#[tokio::test]
async fn discover_at_returns_none_without_racing_to_delete_stale_record() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("serve.json");
    std::fs::write(
        &path,
        serde_json::to_vec(&record(dead_port(), None)).unwrap(),
    )
    .unwrap();
    assert!(discover_at(&path).await.is_none());
    assert!(
        path.exists(),
        "a reader must leave stale cleanup to the lock-owning lifecycle path"
    );
}

#[tokio::test]
async fn discover_at_preserves_record_if_pid_is_still_alive() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("serve.json");
    let live_rec = Discovery {
        pid: std::process::id(),
        version: env!("CARGO_PKG_VERSION").into(),
        process_birth_token: None,
        port: dead_port(),
        token: None,
        started_at: 0,
        local_endpoint: None,
        grace_secs: None,
        protocol: nuo_protocol::PROTOCOL_VERSION,
    };
    std::fs::write(&path, serde_json::to_vec(&live_rec).unwrap()).unwrap();
    assert!(discover_at(&path).await.is_none());
    assert!(
        path.exists(),
        "discovery file for living PID must NOT be deleted on transient probe fail"
    );
}

#[tokio::test]
async fn discover_at_tolerates_missing_and_corrupt_files() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("serve.json");
    assert!(discover_at(&path).await.is_none());
    std::fs::write(&path, b"not json").unwrap();
    assert!(discover_at(&path).await.is_none());
    assert!(path.exists());
}

/// End to end: a server that sends a frame this build cannot
/// model must **not** end the client's attachment.
///
/// The real incident: a server binary replaced on disk kept running and
/// kept emitting the deleted `RetryResolved` variant. The decoder reported
/// it as `Err`, the reader task read `Err` as "the socket died", and the
/// synthesized `Exit` closed the window — with the attach line
/// (`nuo: connecting to the session server…`) the only thing the operator
/// ever saw.
///
/// This drives the actual attach path over a socket pair: a peer answers
/// `Select` with `Welcome`, then sends the unmodelled envelope. The
/// assertion that matters is that the response channel is still *open* and
/// a disclosure arrives — not that the stream ended.
#[tokio::test]
async fn an_unmodelled_frame_after_welcome_does_not_end_the_attachment() {
    let (client_side, mut server_side) = tokio::io::duplex(65536);

    // Minimal server, hand-framed: it must be able to write an envelope no
    // encoder in this build can produce, which is exactly the condition
    // being reproduced.
    tokio::spawn(async move {
        use tokio::io::AsyncReadExt;
        use tokio::io::AsyncWriteExt;

        // Consume the client's `Hello`, reply `ServerHello`, then consume
        // `Subscribe` and reply `Subscribed` + skewed frame.
        let mut prefix = [0u8; 4];
        server_side.read_exact(&mut prefix).await.unwrap();
        let len = u32::from_be_bytes(prefix) as usize;
        let mut hello = vec![0u8; len];
        server_side.read_exact(&mut hello).await.unwrap();

        let server_hello = serde_json::to_vec(&Wire::ServerHello {
            server_id: "srv-drifted".to_string(),
            protocol: PROTOCOL_VERSION,
            version: "0.0.0-test".to_string(),
            started_at: 0,
            phase: ServerPhase::Ready,
            persistence_health: None,
            monitor: None,
        })
        .unwrap();
        server_side
            .write_all(&(server_hello.len() as u32).to_be_bytes())
            .await
            .unwrap();
        server_side.write_all(&server_hello).await.unwrap();
        server_side.flush().await.unwrap();

        server_side.read_exact(&mut prefix).await.unwrap();
        let len = u32::from_be_bytes(prefix) as usize;
        let mut sub = vec![0u8; len];
        server_side.read_exact(&mut sub).await.unwrap();

        let subscribed = serde_json::to_vec(&Wire::Subscribed {
            request_id: 1,
            thread_id: "thread-drifted".to_string(),
            generation: 1,
            phase: nuo_protocol::ThreadPhase::Preparing {
                stage: nuo_protocol::PrepareStage::Thread,
            },
        })
        .unwrap();
        let mut out = Vec::new();
        out.extend_from_slice(&(subscribed.len() as u32).to_be_bytes());
        out.extend_from_slice(&subscribed);

        // The exact shape that killed the client: a `Response` envelope
        // naming a variant this build no longer has.
        const SKEWED: &[u8] = br#"{"type":"Response","response":{"RetryResolved":{"attempt":1}}}"#;
        out.extend_from_slice(&(SKEWED.len() as u32).to_be_bytes());
        out.extend_from_slice(SKEWED);

        server_side.write_all(&out).await.unwrap();
        server_side.flush().await.unwrap();

        // Hold the connection open so the client cannot mistake this for a
        // disconnect — that separation is the whole point.
        tokio::time::sleep(Duration::from_secs(5)).await;
    });

    let (sink, source) = crate::transport::native_framed_split(client_side);
    let handshake =
        finish_handshake_with_project((sink, source), ThreadTarget::Attach { id: None }, None)
            .await
            .expect("the attach itself succeeds: Subscribed arrived first");

    let Handshake::Attached { mut resp_rx, .. } = handshake else {
        panic!("expected an attached handshake");
    };

    // The skew must surface as a disclosure the operator can act on.
    let response = tokio::time::timeout(Duration::from_secs(3), resp_rx.recv())
        .await
        .expect("a disclosure must arrive before the deadline")
        .expect("the channel must still be open — the link is alive");

    match response {
        AgentResponse::Error(message) => {
            assert!(
                message.contains("does not understand"),
                "the disclosure must say the frame was unreadable, got: {message}"
            );
            assert!(
                message.contains("still live"),
                "the disclosure must state the connection survived, got: {message}"
            );
        }
        other => panic!("expected a disclosure, got {other:?}"),
    }

    // And crucially: no `Exit`. The old code synthesized one here, which the
    // TUI applied as `should_quit`.
    let next = tokio::time::timeout(Duration::from_millis(600), resp_rx.recv()).await;
    assert!(
        next.is_err(),
        "a skewed frame must not terminate the session; the reader must simply \
         continue waiting for the next frame"
    );
}

/// Minimal RFC 6455 `Sec-WebSocket-Accept` (SHA-1 + standard Base64) for tests,
/// keeping `nuo-cli` completely free of `tokio-tungstenite` even in tests.
fn test_ws_accept_key(client_key: &str) -> String {
    let mut data = format!("{client_key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11").into_bytes();
    let bit_len = (data.len() as u64) * 8;
    data.push(0x80);
    while (data.len() % 64) != 56 {
        data.push(0);
    }
    data.extend_from_slice(&bit_len.to_be_bytes());

    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    for chunk in data.as_chunks::<64>().0 {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, &word) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A827999),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(word);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }
    let mut digest = [0u8; 20];
    for (i, word) in h.iter().enumerate() {
        digest[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(28);
    for chunk in digest.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = u32::from(*chunk.get(1).unwrap_or(&0));
        let b2 = u32::from(*chunk.get(2).unwrap_or(&0));
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(B64[((n >> 18) & 0x3F) as usize] as char);
        out.push(B64[((n >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 {
            B64[((n >> 6) & 0x3F) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            B64[(n & 0x3F) as usize] as char
        } else {
            '='
        });
    }
    out
}

async fn read_masked_ws_frame(
    socket: &mut tokio::net::TcpStream,
) -> std::io::Result<(u8, Vec<u8>)> {
    use tokio::io::AsyncReadExt;
    let mut head = [0u8; 2];
    socket.read_exact(&mut head).await?;
    let opcode = head[0] & 0x0F;
    let masked = (head[1] & 0x80) != 0;
    let len = match head[1] & 0x7F {
        126 => {
            let mut ext = [0u8; 2];
            socket.read_exact(&mut ext).await?;
            u16::from_be_bytes(ext) as usize
        }
        127 => {
            let mut ext = [0u8; 8];
            socket.read_exact(&mut ext).await?;
            u64::from_be_bytes(ext) as usize
        }
        small => small as usize,
    };
    let mask = if masked {
        let mut m = [0u8; 4];
        socket.read_exact(&mut m).await?;
        Some(m)
    } else {
        None
    };
    let mut payload = vec![0u8; len];
    socket.read_exact(&mut payload).await?;
    if let Some(m) = mask {
        for (i, byte) in payload.iter_mut().enumerate() {
            *byte ^= m[i % 4];
        }
    }
    Ok((opcode, payload))
}

async fn write_server_ws_frame(
    socket: &mut tokio::net::TcpStream,
    opcode: u8,
    payload: &[u8],
) -> std::io::Result<()> {
    use tokio::io::AsyncWriteExt;
    let mut frame = Vec::with_capacity(10 + payload.len());
    frame.push(0x80 | (opcode & 0x0F));
    if payload.len() < 126 {
        frame.push(payload.len() as u8);
    } else if payload.len() <= u16::MAX as usize {
        frame.push(126);
        frame.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    } else {
        frame.push(127);
        frame.extend_from_slice(&(payload.len() as u64).to_be_bytes());
    }
    frame.extend_from_slice(payload);
    socket.write_all(&frame).await?;
    socket.flush().await
}

/// `[INV-RESILIENCE-03]`: client WebSocket links run over `netune`'s
/// owned `WsSession` with bearer auth and real Ping/Pong liveness, surviving
/// multiple heartbeat cycles while carrying `Wire` frames.
#[tokio::test]
async fn netune_ws_session_wire_roundtrip_and_liveness() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();

    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut req = Vec::new();
        let mut buf = [0u8; 2048];
        loop {
            let n = socket.read(&mut buf).await.unwrap();
            assert!(n > 0);
            req.extend_from_slice(&buf[..n]);
            if req.windows(4).any(|w| w == b"\r\n\r\n") {
                break;
            }
        }
        let req_str = String::from_utf8_lossy(&req);
        assert!(
            req_str
                .lines()
                .any(|l| l.eq_ignore_ascii_case("authorization: Bearer test-secret")),
            "expected bearer authorization header, got:\n{req_str}"
        );
        let key = req_str
            .lines()
            .find_map(|line| {
                let (k, v) = line.split_once(':')?;
                k.eq_ignore_ascii_case("sec-websocket-key")
                    .then(|| v.trim().to_string())
            })
            .unwrap();
        let accept = test_ws_accept_key(&key);
        let reply = format!(
            "HTTP/1.1 101 Switching Protocols\r\n\
             Upgrade: websocket\r\n\
             Connection: Upgrade\r\n\
             Sec-WebSocket-Accept: {accept}\r\n\r\n"
        );
        socket.write_all(reply.as_bytes()).await.unwrap();
        socket.flush().await.unwrap();

        let mut pings = 0usize;
        while let Ok((opcode, payload)) = read_masked_ws_frame(&mut socket).await {
            match opcode {
                0x1 => {
                    let wire: Wire = serde_json::from_slice(&payload).unwrap();
                    match wire {
                        Wire::Hello { .. } => {
                            let hello = serde_json::to_vec(&Wire::ServerHello {
                                server_id: "srv-ws".to_string(),
                                protocol: PROTOCOL_VERSION,
                                version: "0.0.0-test".to_string(),
                                started_at: 0,
                                phase: ServerPhase::Ready,
                                persistence_health: None,
                                monitor: None,
                            })
                            .unwrap();
                            write_server_ws_frame(&mut socket, 0x1, &hello)
                                .await
                                .unwrap();
                        }
                        Wire::Subscribe { request_id, .. } => {
                            let sub = serde_json::to_vec(&Wire::Subscribed {
                                request_id,
                                thread_id: "ws-live".to_string(),
                                generation: 1,
                                phase: nuo_protocol::ThreadPhase::Ready,
                            })
                            .unwrap();
                            write_server_ws_frame(&mut socket, 0x1, &sub).await.unwrap();
                        }
                        other => panic!("unexpected wire frame: {other:?}"),
                    }
                }
                0x9 => {
                    pings += 1;
                    write_server_ws_frame(&mut socket, 0xA, &payload)
                        .await
                        .unwrap();
                    if pings >= 2 {
                        let notice = serde_json::to_vec(&Wire::Response {
                            thread_id: "ws-live".into(),
                            response: AgentResponse::Error("heartbeat-survived".to_string()),
                            generation: 1,
                        })
                        .unwrap();
                        write_server_ws_frame(&mut socket, 0x1, &notice)
                            .await
                            .unwrap();
                    }
                }
                0x8 => break,
                _ => {}
            }
        }
        pings
    });

    let url = format!("ws://127.0.0.1:{port}/");
    let (sink, source) = connect_ws_wire(
        &url,
        Some("test-secret"),
        netune::WsSessionConfig::default()
            .with_ping_interval(Duration::from_millis(45))
            .with_pong_timeout(Duration::from_millis(150)),
    )
    .await
    .expect("connect_ws_wire must succeed");

    let handshake =
        finish_handshake_with_project((sink, source), ThreadTarget::Attach { id: None }, None)
            .await
            .expect("handshake over netune WsSession must succeed");

    let Handshake::Attached {
        req_tx,
        mut resp_rx,
        session_id,
        ..
    } = handshake
    else {
        panic!("expected Attached");
    };
    assert_eq!(session_id, "ws-live");

    // Wait for the server's post-2-ping message, proving the session stayed
    // alive across multiple ping/pong cycles well past `pong_timeout`.
    let msg = tokio::time::timeout(Duration::from_secs(3), resp_rx.recv())
        .await
        .expect("must survive heartbeat cycles")
        .expect("channel open");
    assert!(matches!(msg, AgentResponse::Error(ref text) if text == "heartbeat-survived"));

    drop(req_tx);
    let pings = tokio::time::timeout(Duration::from_secs(3), server)
        .await
        .expect("server completes")
        .expect("server join");
    assert!(
        pings >= 2,
        "expected at least 2 heartbeat pings, got {pings}"
    );
}

#[tokio::test]
async fn attach_error_distinguishes_transport_failures_from_uncoded_server_refusals() {
    let (client_io, server_io) = tokio::io::duplex(4096);
    let server_task = tokio::spawn(async move {
        let (mut sink, mut source) = native_framed_split(server_io);
        let _hello = source.next().await;
        sink.send(Wire::Error {
            request_id: None,
            message: "unauthorized".to_string(),
            code: None,
        })
        .await
        .unwrap();
    });

    let err = finish_handshake_with_project(
        native_framed_split(client_io),
        ThreadTarget::Attach { id: None },
        None,
    )
    .await
    .err()
    .expect("uncoded server Wire::Error must fail handshake");
    server_task.await.unwrap();

    assert_eq!(err.code(), None);
    assert!(
        !err.is_transport_failure(),
        "explicit server Wire::Error without a code must NOT be retried as a transport outage"
    );

    let dial_err = AttachError::transport("connection refused");
    assert!(dial_err.is_transport_failure());
}

async fn test_link() -> (ServerLink, Framed<tokio::io::DuplexStream, NativeWireCodec>) {
    let (io, peer) = tokio::io::duplex(65536);
    let mut peer = Framed::new(peer, NativeWireCodec);
    let (link, ()) = tokio::join!(finish_server_hello(native_framed_split(io), None), async {
        assert!(matches!(
            peer.next().await,
            Some(Ok(WireFrame::Wire(Wire::Hello { .. })))
        ));
        peer.send(Wire::ServerHello {
            server_id: "test".into(),
            protocol: PROTOCOL_VERSION,
            version: "test".into(),
            started_at: 0,
            phase: ServerPhase::Ready,
            persistence_health: None,
            monitor: None,
        })
        .await
        .unwrap();
    });
    (link.unwrap(), peer)
}

#[tokio::test]
async fn reversed_control_replies_and_drain_resolve_all_waiters() {
    let (link, mut peer) = test_link().await;
    let mut replies = Vec::new();
    for _ in 0..3 {
        let (reply_tx, reply_rx) = tokio::sync::oneshot::channel();
        link.req_tx
            .try_send(ClientOutbound::Control {
                request: ControlRequest::GetServerEndpoints,
                reply_tx,
            })
            .unwrap();
        replies.push(reply_rx);
    }
    for id in 1..=3 {
        assert!(
            matches!(peer.next().await,Some(Ok(WireFrame::Wire(Wire::Control{request_id,..}))) if request_id==id)
        );
    }
    for id in [2, 1] {
        peer.send(Wire::ControlReply {
            request_id: id,
            ok: true,
            payload: Some(id.to_string()),
            thread_id: None,
            code: None,
            error: None,
        })
        .await
        .unwrap();
    }
    peer.send(Wire::Monitor {
        event: MonitorEvent::ServerPhaseChanged(ServerPhase::Draining {
            reason: Some("maintenance".into()),
        }),
    })
    .await
    .unwrap();
    drop(peer);
    let reason = tokio::time::timeout(Duration::from_secs(2), link.closed_rx)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(
        reason,
        crate::transport::LinkLoss::ServerShutdown("server is shutting down (maintenance)".into()),
        "an orderly drain is its own kind of loss, not a transport fault"
    );
    for (i, reply) in replies.into_iter().enumerate() {
        let result = reply.await.unwrap();
        if i < 2 {
            assert_eq!(result.unwrap().payload, Some((i + 1).to_string()))
        } else {
            assert_eq!(result.unwrap_err().message, reason.detail())
        }
    }
    assert!(link.req_tx.is_closed());
}

/// A consumer that stops reading is **backpressure**, not a wire failure
/// (`[INV-FLOW-01]`): the reader parks on the full queue, the socket stops
/// being drained, and the server's writer stops — nothing is dropped and
/// nothing is declared dead. Draining the consumer must yield every frame, in
/// order, over the same live link.
#[tokio::test]
async fn a_slow_consumer_backpressures_the_link_instead_of_killing_it() {
    let (link, mut peer) = test_link().await;
    peer.send(Wire::Subscribed {
        request_id: 1,
        thread_id: "test".into(),
        generation: 1,
        phase: nuo_protocol::ThreadPhase::Ready,
    })
    .await
    .unwrap();

    // Overflow the queue before anyone reads it.
    let capacity = link.resp_rx.max_capacity();
    let total = capacity + 64;
    for i in 0..total {
        peer.send(Wire::Response {
            thread_id: "test".into(),
            generation: 1,
            response: AgentResponse::Error(format!("queued {i}")),
        })
        .await
        .unwrap();
    }

    let ServerLink {
        resp_rx: mut rx,
        mut closed_rx,
        ..
    } = link;

    assert!(
        tokio::time::timeout(Duration::from_millis(150), &mut closed_rx)
            .await
            .is_err(),
        "an unconsumed queue must hold the reader, never end the link"
    );

    // The first frame is the subscription ack; the rest are the overflow.
    assert!(matches!(
        tokio::time::timeout(Duration::from_secs(5), rx.recv())
            .await
            .unwrap(),
        Some(AgentResponse::ThreadSubscribed { .. })
    ));
    for i in 0..total {
        let frame = tokio::time::timeout(Duration::from_secs(5), rx.recv())
            .await
            .unwrap_or_else(|_| panic!("frame {i} must arrive once the consumer drains"))
            .expect("the channel stays open");
        match frame {
            AgentResponse::Error(text) => assert_eq!(text, format!("queued {i}")),
            other => panic!("unexpected frame {other:?}"),
        }
    }
    assert!(
        tokio::time::timeout(Duration::from_millis(100), &mut closed_rx)
            .await
            .is_err(),
        "after a full drain the link is still healthy"
    );
}

#[tokio::test]
async fn simultaneous_hellos_keep_their_own_posture() {
    async fn check(posture: HumanChannelPosture) {
        let (io, peer) = tokio::io::duplex(1024);
        let (mut sink, mut stream) = native_framed_split(io);
        let mut peer = Framed::new(peer, NativeWireCodec);
        let (result, ()) = tokio::join!(
            attach::exchange_hello(&mut sink, &mut stream, None, posture),
            async {
                assert!(
                    matches!(peer.next().await,Some(Ok(WireFrame::Wire(Wire::Hello{posture:p,..}))) if p==posture)
                );
                peer.send(Wire::Error {
                    request_id: None,
                    message: "test".into(),
                    code: Some("refused".into()),
                })
                .await
                .unwrap();
            }
        );
        assert_eq!(result.unwrap_err().code(), Some("refused"));
    }
    tokio::join!(
        check(HumanChannelPosture::Interactive),
        check(HumanChannelPosture::Autonomous)
    );
}

#[tokio::test]
async fn one_thread_exiting_does_not_quit_the_other_view() {
    let (mut link, mut peer) = test_link().await;
    for (generation, id) in [(1, "a"), (2, "b")] {
        peer.send(Wire::Subscribed {
            request_id: generation,
            thread_id: id.into(),
            generation,
            phase: nuo_protocol::ThreadPhase::Ready,
        })
        .await
        .unwrap();
    }
    for id in ["a", "b"] {
        assert!(
            matches!(link.resp_rx.recv().await, Some(AgentResponse::ThreadSubscribed{thread_id, ..}) if thread_id == id)
        );
    }
    link.req_tx
        .send(AgentRequest::EndThread.into())
        .await
        .unwrap();
    assert!(
        matches!(link.resp_rx.recv().await, Some(AgentResponse::Error(message)) if message.contains("Select a thread"))
    );
    for (generation, id) in [(1, "a"), (1, "b"), (1, "a")] {
        peer.send(Wire::Response {
            thread_id: id.into(),
            generation,
            response: AgentResponse::Exit,
        })
        .await
        .unwrap();
    }
    peer.send(Wire::Response {
        thread_id: "b".into(),
        generation: 2,
        response: AgentResponse::Error("still live".into()),
    })
    .await
    .unwrap();
    drop(peer);
    assert!(
        matches!(link.resp_rx.recv().await, Some(AgentResponse::Error(message)) if message=="still live")
    );
    assert!(link.closed_rx.await.unwrap().is_some());
}

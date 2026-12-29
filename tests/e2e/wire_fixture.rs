//! Hermetic Wire fixture for CLI acceptance.
//!
//! Serves the CLI's local endpoint directly over a Unix domain socket with
//! `NativeWireCodec` framing: handshake, monitor snapshot, `ListThreads`, thread
//! subscription and one `pong` round. It never spawns `nuo-server`, never reads
//! a real instance and never reaches a provider. Discovery lives inside a
//! disposable `NUO_HOME` with a private socket, so `nuo` discovers it through
//! its normal production path.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::io::{self, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use nuo_protocol::discovery::Discovery;
use nuo_protocol::wire::Wire;
use nuo_protocol::{
    AgentRequest, AgentResponse, ControlRequest, LocalEndpoint, MonitorSnapshot, MonitoredThread,
    PROTOCOL_VERSION, PersistenceHealth, RoundEvent, RoundScope, RoundSummary, ServerPhase,
    ThreadActivity, ThreadHosting, ThreadPhase, ThreadPhaseUpdate, ThreadSnapshot,
};

const THREAD_ID: &str = "fixture-thread-1";
const TOKEN: &str = "fixture-secret-token";

/// A disposable `NUO_HOME` served by an in-process Wire peer.
pub struct WireFixture {
    _tmp: tempfile::TempDir,
    home: PathBuf,
    project: PathBuf,
    stop: Arc<AtomicBool>,
    accept: Option<JoinHandle<()>>,
}

impl WireFixture {
    pub fn new() -> io::Result<Self> {
        let tmp = tempfile::tempdir()?;
        let home = tmp.path().join("home");
        let project = tmp.path().join("project");
        std::fs::create_dir_all(&project)?;

        let instance = home.join("nuo-server").join("instance");
        std::fs::create_dir_all(&instance)?;
        std::fs::set_permissions(&instance, std::fs::Permissions::from_mode(0o700))?;

        let socket_path = instance.join("server.sock");
        let listener = UnixListener::bind(&socket_path)?;
        std::fs::set_permissions(&socket_path, std::fs::Permissions::from_mode(0o600))?;
        listener.set_nonblocking(true)?;

        let rows = fixture_rows(&project);
        let record = Discovery {
            pid: std::process::id(),
            process_birth_token: None,
            port: 0,
            token: Some(TOKEN.to_string()),
            started_at: 0,
            local_endpoint: Some(LocalEndpoint::UnixSocket(socket_path)),
            version: env!("CARGO_PKG_VERSION").to_string(),
            grace_secs: None,
            protocol: PROTOCOL_VERSION,
        };
        let record_path = instance.join("server.json");
        std::fs::write(&record_path, serde_json::to_vec(&record).unwrap())?;
        std::fs::set_permissions(&record_path, std::fs::Permissions::from_mode(0o600))?;

        let snapshot = MonitorSnapshot {
            server_id: "fixture-server".to_string(),
            server_phase: ServerPhase::Ready,
            project_root: project.display().to_string(),
            server_started_at: 0,
            threads: rows,
            tasks: Vec::new(),
            persistence_health: Some(PersistenceHealth::Healthy),
            storage: None,
        };

        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let accept = thread::spawn(move || {
            while !thread_stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = serve_connection(stream, &snapshot);
                    }
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });

        Ok(Self {
            _tmp: tmp,
            home,
            project,
            stop,
            accept: Some(accept),
        })
    }

    pub fn home(&self) -> &Path {
        &self.home
    }

    pub fn project(&self) -> &Path {
        &self.project
    }
}

impl Drop for WireFixture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(accept) = self.accept.take() {
            let _ = accept.join();
        }
    }
}

fn fixture_rows(project: &Path) -> Vec<MonitoredThread> {
    let mut hosted = MonitoredThread::empty(THREAD_ID.to_string());
    hosted.title = Some("Fixture hosted thread".to_string());
    hosted.overview = "Fixture hosted thread".to_string();
    hosted.created_at = 1_700_000_000;
    hosted.updated_at = 1_700_000_010;
    hosted.message_count = 2;
    hosted.hosting = ThreadHosting::Hosted;
    hosted.status = ThreadActivity::Idle;
    hosted.role = "developer".to_string();
    hosted.project_root = project.display().to_string();

    let mut dormant = MonitoredThread::empty("fixture-thread-2".to_string());
    dormant.title = Some("Fixture dormant thread".to_string());
    dormant.overview = "Fixture dormant thread".to_string();
    dormant.created_at = 1_699_999_000;
    dormant.updated_at = 1_699_999_100;
    dormant.message_count = 1;
    dormant.hosting = ThreadHosting::Dormant;
    dormant.status = ThreadActivity::Idle;
    dormant.role = "developer".to_string();
    dormant.project_root = project.display().to_string();

    vec![dormant, hosted]
}

fn read_frame(stream: &mut UnixStream) -> io::Result<Option<Wire>> {
    let mut length = [0u8; 4];
    match stream.read_exact(&mut length) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(error) => return Err(error),
    }
    let length = u32::from_be_bytes(length) as usize;
    let mut payload = vec![0u8; length];
    stream.read_exact(&mut payload)?;
    serde_json::from_slice(&payload)
        .map(Some)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

fn write_frame(stream: &mut UnixStream, wire: &Wire) -> io::Result<()> {
    let payload = serde_json::to_vec(wire)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    stream.write_all(&(payload.len() as u32).to_be_bytes())?;
    stream.write_all(&payload)?;
    stream.flush()
}

fn serve_connection(mut stream: UnixStream, snapshot: &MonitorSnapshot) -> io::Result<()> {
    while let Some(wire) = read_frame(&mut stream)? {
        match wire {
            Wire::Hello { monitor, .. } => {
                let hello = Wire::ServerHello {
                    server_id: "fixture-server".to_string(),
                    protocol: PROTOCOL_VERSION,
                    version: env!("CARGO_PKG_VERSION").to_string(),
                    started_at: 0,
                    phase: ServerPhase::Ready,
                    persistence_health: Some(PersistenceHealth::Healthy),
                    monitor: monitor.map(|_| snapshot.clone()),
                };
                write_frame(&mut stream, &hello)?;
            }
            Wire::Control {
                request_id,
                request,
            } => {
                let (ok, payload, error) = match request {
                    ControlRequest::ListThreads { .. } => (
                        true,
                        Some(serde_json::to_string(&snapshot.threads).unwrap()),
                        None,
                    ),
                    _ => (
                        false,
                        None,
                        Some("fixture control verb is not implemented".to_string()),
                    ),
                };
                let reply = Wire::ControlReply {
                    request_id,
                    ok,
                    thread_id: None,
                    error,
                    code: None,
                    payload,
                };
                write_frame(&mut stream, &reply)?;
            }
            Wire::Subscribe { request_id, .. } => {
                let subscribed = Wire::Subscribed {
                    request_id,
                    thread_id: THREAD_ID.to_string(),
                    generation: 1,
                    phase: ThreadPhase::Ready,
                };
                write_frame(&mut stream, &subscribed)?;

                let thread: ThreadSnapshot = serde_json::from_value(serde_json::json!({
                    "thread_id": THREAD_ID,
                    "round_counter": 0,
                    "messages": [],
                    "provider": "fixture-provider",
                    "model": "fixture-model",
                }))
                .unwrap();
                write_response(
                    &mut stream,
                    THREAD_ID,
                    AgentResponse::ThreadSnapshot(Box::new(thread)),
                )?;
                write_response(
                    &mut stream,
                    THREAD_ID,
                    AgentResponse::ThreadPhase(ThreadPhaseUpdate {
                        thread_id: THREAD_ID.to_string(),
                        phase: ThreadPhase::Ready,
                    }),
                )?;
            }
            Wire::Request { thread_id, request } => match request {
                AgentRequest::Prompt { text, .. } => {
                    write_response(
                        &mut stream,
                        &thread_id,
                        AgentResponse::Round {
                            thread_id: thread_id.clone(),
                            scope: RoundScope::Session {
                                event: RoundEvent::Text("pong".to_string()),
                            },
                        },
                    )?;
                    if text == "premature exit" {
                        write_response(&mut stream, &thread_id, AgentResponse::Exit)?;
                        continue;
                    }
                    if text == "superseded" {
                        write_response(
                            &mut stream,
                            &thread_id,
                            AgentResponse::Round {
                                thread_id: thread_id.clone(),
                                scope: RoundScope::Session {
                                    event: RoundEvent::RoundInterrupted(
                                        nuo_protocol::RoundInterrupt {
                                            reason: nuo_protocol::RoundInterruptReason::Superseded,
                                            at_ms: 42,
                                            round: Some(1),
                                            detail: None,
                                        },
                                    ),
                                },
                            },
                        )?;
                        // The next caller's completion must not turn this one
                        // into a successful response.
                    }
                    write_response(
                        &mut stream,
                        &thread_id,
                        AgentResponse::Round {
                            thread_id: thread_id.clone(),
                            scope: RoundScope::Session {
                                event: RoundEvent::RoundCompleted(RoundSummary {
                                    round: 1,
                                    output_tokens: 1,
                                    duration_ms: 1,
                                    paused_ms: 0,
                                    generation_ms: 1,
                                    session_revision: 0,
                                }),
                            },
                        },
                    )?;
                }
                AgentRequest::EndThread => {
                    write_response(&mut stream, &thread_id, AgentResponse::Exit)?;
                }
                _ => {}
            },
            _ => {}
        }
    }
    Ok(())
}

fn write_response(
    stream: &mut UnixStream,
    thread_id: &str,
    response: AgentResponse,
) -> io::Result<()> {
    write_frame(
        stream,
        &Wire::Response {
            thread_id: thread_id.to_string(),
            response,
            generation: 1,
        },
    )
}

fn run_cli(bin: &Path, fixture: &WireFixture, args: &[&str]) -> Output {
    let mut command = Command::new(bin);
    command
        .args(args)
        .current_dir(fixture.project())
        .env_clear()
        .env("HOME", fixture.home())
        .env("NUO_HOME", fixture.home())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().expect("spawn the nuo CLI");
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if child.try_wait().unwrap().is_some() {
            break;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("nuo {args:?} did not exit within 20s");
        }
        thread::sleep(Duration::from_millis(20));
    }
    child.wait_with_output().expect("collect nuo output")
}

#[test]
fn status_and_thread_list_need_only_a_wire_peer() {
    let fixture = WireFixture::new().unwrap();
    let bin = PathBuf::from(env!("CARGO_BIN_EXE_nuo"));

    let check = run_cli(&bin, &fixture, &["status", "--check", "--json"]);
    assert!(
        check.status.success(),
        "status --check failed: {}",
        String::from_utf8_lossy(&check.stderr)
    );
    let check_json: serde_json::Value = serde_json::from_slice(&check.stdout).unwrap();
    assert_eq!(check_json["ok"], true, "check payload: {check_json}");
    assert_eq!(check_json["protocol"], PROTOCOL_VERSION);
    assert!(
        !String::from_utf8_lossy(&check.stdout).contains(TOKEN),
        "probe output leaked the discovery token"
    );

    let status = run_cli(&bin, &fixture, &["status", "--json"]);
    assert!(
        status.status.success(),
        "status --json failed: {}",
        String::from_utf8_lossy(&status.stderr)
    );
    let status_text = String::from_utf8_lossy(&status.stdout);
    assert!(
        !status_text.contains(TOKEN),
        "status leaked the discovery token"
    );
    let status_json: serde_json::Value = serde_json::from_slice(&status.stdout).unwrap();
    assert_eq!(
        status_json["snapshot"]["threads"][1]["id"], THREAD_ID,
        "status payload: {status_json}"
    );

    let listing = run_cli(&bin, &fixture, &["thread", "ls", "--json"]);
    assert!(
        listing.status.success(),
        "thread ls failed: {}",
        String::from_utf8_lossy(&listing.stderr)
    );
    let rows: Vec<MonitoredThread> = serde_json::from_slice(&listing.stdout).unwrap();
    assert_eq!(rows.len(), 2, "rows: {rows:?}");
    assert_eq!(rows[0].id, "fixture-thread-2");
    assert_eq!(rows[1].id, THREAD_ID);
    assert_eq!(rows[1].hosting, ThreadHosting::Hosted);
}

#[cfg(not(feature = "interactive"))]
#[test]
fn management_build_rejects_headless_prompts() {
    let fixture = WireFixture::new().unwrap();
    let bin = Path::new(env!("CARGO_BIN_EXE_nuo"));
    let output = run_cli(bin, &fixture, &["--headless", "-p", "ping", "--json"]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("interactive"));
}

#[cfg(feature = "interactive")]
#[test]
fn interrupted_headless_turn_cannot_claim_a_later_completion() {
    let fixture = WireFixture::new().unwrap();
    let bin = PathBuf::from(env!("CARGO_BIN_EXE_nuo"));
    for prompt in ["superseded", "premature exit"] {
        let output = run_cli(&bin, &fixture, &["--headless", "-p", prompt, "--json"]);
        assert!(!output.status.success());
        let events: Vec<serde_json::Value> = String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert!(events.iter().any(|e| e["delta"] == "pong"));
        assert!(!events.iter().any(|e| e["type"] == "round_completed"));
        if prompt == "superseded" {
            let stop = events.last().unwrap();
            assert_eq!(stop["type"], "round_interrupted");
            assert_eq!(stop["reason"], "superseded");
        } else {
            assert!(String::from_utf8_lossy(&output.stderr).contains("thread ended"));
        }
    }
}

#[cfg(feature = "interactive")]
#[test]
fn headless_turn_streams_against_the_wire_fixture() {
    let fixture = WireFixture::new().unwrap();
    let bin = PathBuf::from(env!("CARGO_BIN_EXE_nuo"));

    let output = run_cli(&bin, &fixture, &["--headless", "-p", "ping", "--json"]);
    assert!(
        output.status.success(),
        "headless run failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let events: Vec<serde_json::Value> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert!(
        events.iter().any(|event| event["type"] == "session_init"
            && event["provider"] == "fixture-provider"
            && event["model"] == "fixture-model"),
        "missing session_init: {events:?}"
    );
    assert!(
        events
            .iter()
            .any(|event| event["type"] == "text_delta" && event["delta"] == "pong"),
        "missing text delta: {events:?}"
    );
    assert!(
        events
            .iter()
            .any(|event| event["type"] == "round_completed"),
        "missing round_completed: {events:?}"
    );
}

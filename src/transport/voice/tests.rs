use super::*;
use crate::transport::native_framed_split;
use nuo_protocol::wire::NativeWireCodec;
use tokio::io::{DuplexStream, duplex};
use tokio::sync::oneshot;
use tokio_util::codec::Framed;

const FORMAT: Format = Format::Pcm16Khz;
const SIZE: usize = FORMAT.frame_bytes();

fn options() -> Options {
    Options {
        provider: "studio-voice".into(),
        consent: true,
        format: FORMAT,
        input: "-".into(),
        output: "-".into(),
        interrupt_after: None,
    }
}

struct Peer(Framed<DuplexStream, NativeWireCodec>);

impl Peer {
    async fn request(&mut self) -> Request {
        let message = timeout(Duration::from_secs(1), self.0.next())
            .await
            .unwrap();
        let Some(Ok(WireFrame::Wire(Wire::Voice { request }))) = message else {
            panic!("expected voice request");
        };
        request
    }

    async fn event(&mut self, event: Event) {
        self.0.send(Wire::VoiceEvent { event }).await.unwrap();
    }

    async fn audio(&mut self, seq: u64, sample: u8) {
        self.event(Event::Audio {
            seq,
            pcm: encode(&[sample; SIZE]),
        })
        .await;
    }
}

struct Call {
    peer: Peer,
    mic: DuplexStream,
    speaker: DuplexStream,
    cancel: oneshot::Sender<()>,
    client: tokio::task::JoinHandle<Result<(), String>>,
}

async fn connected(options: Options, speaker_capacity: usize) -> Call {
    let (client, server) = duplex(8192);
    let mut peer = Peer(Framed::new(server, NativeWireCodec));
    let (tx, rx) = native_framed_split(client);
    let (mic, capture) = duplex(SIZE);
    let (speaker, playback) = duplex(speaker_capacity);
    let (cancel, signal) = oneshot::channel();
    let open = options.request();
    let client = tokio::spawn(async move {
        session(
            &options,
            tx,
            rx,
            || Ok((Box::new(capture), Box::new(playback))),
            async {
                signal.await.unwrap();
                Ok(())
            },
        )
        .await
    });
    assert_eq!(peer.request().await, open);
    peer.event(Event::Ready { format: FORMAT }).await;
    Call {
        peer,
        mic,
        speaker,
        cancel,
        client,
    }
}

#[tokio::test(start_paused = true)]
async fn ready_requires_consent_and_the_offered_format() {
    for consent in [false, true] {
        let mut settings = options();
        settings.consent = consent;
        let (client, server) = duplex(8192);
        let (tx, rx) = native_framed_split(client);
        let mut peer = Peer(Framed::new(server, NativeWireCodec));
        peer.event(Event::Ready {
            format: Format::Pcm24Khz,
        })
        .await;
        let result = session(
            &settings,
            tx,
            rx,
            || panic!("must not acquire devices"),
            std::future::pending(),
        )
        .await;
        assert!(result.is_err());
        if consent {
            assert_eq!(peer.request().await, settings.request());
        }
        assert!(peer.0.next().await.is_none());
    }
}

#[tokio::test(start_paused = true)]
async fn duplex_stream_obeys_independent_credits() {
    let mut call = connected(options(), 8).await;
    call.mic.write_all(&[1; SIZE]).await.unwrap();
    assert_eq!(
        call.peer.request().await,
        Request::Audio {
            seq: 0,
            pcm: encode(&[1; SIZE])
        }
    );
    call.mic.write_all(&[2; SIZE]).await.unwrap();
    call.peer.audio(0, 3).await;
    let mut reply = vec![0; SIZE];
    call.speaker.read_exact(&mut reply[..8]).await.unwrap();
    // No ack yet. Even after 20ms the next capture frame stays at its source.
    assert!(
        timeout(Duration::from_millis(100), call.mic.write(&[9]))
            .await
            .is_err()
    );
    // The speaker is full, but capture must resume as soon as it receives credit.
    call.peer.event(Event::Ack { seq: 0 }).await;
    assert_eq!(
        call.peer.request().await,
        Request::Audio {
            seq: 1,
            pcm: encode(&[2; SIZE])
        }
    );
    call.mic.shutdown().await.unwrap();
    call.peer.event(Event::Ack { seq: 1 }).await;
    assert_eq!(call.peer.request().await, Request::Finish);
    call.speaker.read_exact(&mut reply[8..]).await.unwrap();
    assert_eq!(reply, [3; SIZE]);
    assert_eq!(call.peer.request().await, Request::Played { seq: 0 });
    // Input EOF still permits trailing playback.
    call.peer.audio(1, 4).await;
    call.speaker.read_exact(&mut reply).await.unwrap();
    assert_eq!(reply, [4; SIZE]);
    assert_eq!(call.peer.request().await, Request::Played { seq: 1 });
    call.peer.event(Event::Ended).await;
    call.client.await.unwrap().unwrap();
}

#[tokio::test(start_paused = true)]
async fn disconnect_releases_blocked_capture_and_playback() {
    for revoked in [false, true] {
        let mut call = connected(options(), 4).await;
        // No input available. Output blocks after writing just four bytes.
        call.peer.audio(0, 3).await;
        let mut data = [0; 4];
        call.speaker.read_exact(&mut data).await.unwrap();
        if revoked {
            call.peer
                .event(Event::Error {
                    code: "revoked".into(),
                })
                .await;
        } else {
            drop(call.peer);
        }
        let error = timeout(Duration::from_millis(50), call.client)
            .await
            .unwrap()
            .unwrap()
            .unwrap_err();
        assert!(error.contains(if revoked { "revoked" } else { "lost" }));
        assert!(call.mic.write(&[1]).await.is_err());
        let mut tail = Vec::new();
        call.speaker.read_to_end(&mut tail).await.unwrap();
        assert!(tail.len() <= 4);
    }
}

#[tokio::test(start_paused = true)]
async fn interrupt_and_cancel_discard_late_audio() {
    for cancel in [false, true] {
        let mut settings = options();
        settings.interrupt_after = NonZeroU64::new(1);
        let mut call = connected(settings, 8).await;
        call.peer.audio(0, 7).await;
        let mut audio = Vec::new();
        if cancel {
            call.speaker.read_u8().await.unwrap();
            call.cancel.send(()).unwrap();
            // Race a late frame with cancellation while playback is blocked.
            call.peer.audio(1, 8).await;
            assert_eq!(call.peer.request().await, Request::Cancel);
        } else {
            call.speaker.read_to_end(&mut audio).await.unwrap();
            assert_eq!(audio, [7; SIZE]);
            assert_eq!(call.peer.request().await, Request::Interrupt);
        }
        assert_eq!(call.client.await.unwrap().is_err(), cancel);
        assert!(call.mic.write(&[1]).await.is_err());
        call.speaker.read_to_end(&mut audio).await.unwrap();
        assert!(audio.iter().all(|byte| *byte == 7));
        assert!(call.peer.0.next().await.is_none());
    }
}

#[tokio::test(start_paused = true)]
async fn malformed_or_partial_frames_cannot_reach_the_peer() {
    for event in [
        Event::Ack { seq: 0 },
        Event::Audio {
            seq: 1,
            pcm: encode(&[4; SIZE]),
        },
        Event::Audio {
            seq: 0,
            pcm: encode(&[4; SIZE + 2]),
        },
        Event::Ended,
    ] {
        let mut call = connected(options(), SIZE).await;
        call.peer.event(event).await;
        assert!(call.client.await.unwrap().is_err());
        assert_eq!(call.speaker.read(&mut [0]).await.unwrap(), 0);
    }
    let mut call = connected(options(), SIZE).await;
    call.mic.write_all(&[1; SIZE - 1]).await.unwrap();
    call.mic.shutdown().await.unwrap();
    assert!(call.client.await.unwrap().unwrap_err().contains("partial"));
    assert!(call.peer.0.next().await.is_none());
}

#[tokio::test]
async fn opening_audio_devices_never_overwrites_an_existing_file() {
    let root = tempfile::tempdir().unwrap();
    let mut settings = options();
    settings.input = root.path().join("in.pcm");
    settings.output = root.path().join("out.pcm");
    std::fs::write(&settings.input, [9; SIZE]).unwrap();
    std::fs::write(&settings.output, b"original").unwrap();
    assert!(devices::open(&settings).is_err());
    assert_eq!(std::fs::read(settings.output).unwrap(), b"original");
}

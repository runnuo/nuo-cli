//! One consented call per local connection. No reconnect, replay or background
//! capture tasks. Closing the session also drops both audio endpoints.
use super::{BoxWireSink, BoxWireStream, ServerPhase, Wire, WireFrame, attach, control};
use futures::{SinkExt, StreamExt};
use nuo_protocol::voice::{Event, Format, Request, decode, encode};
use std::{io, num::NonZeroU64, path::PathBuf, time::Duration};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::time::{Instant, sleep_until, timeout};

mod devices;
#[cfg(test)]
mod tests;

const OPEN_TIMEOUT: Duration = Duration::from_secs(10);
const IDLE_TIMEOUT: Duration = Duration::from_secs(30);
const FRAME_TIME: Duration = Duration::from_millis(20);

// Keep file/pipe streams on the sample clock without accumulating timer
// rounding errors. After a stall, resume at normal speed without a burst.
fn next_frame(previous: Instant) -> Instant {
    let next = previous + FRAME_TIME;
    let now = Instant::now();
    if next > now { next } else { now + FRAME_TIME }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    pub provider: String,
    pub consent: bool,
    pub format: Format,
    pub input: PathBuf,
    pub output: PathBuf,
    pub interrupt_after: Option<NonZeroU64>,
}

impl Options {
    fn request(&self) -> Request {
        Request::Open {
            provider: self.provider.clone(),
            consent: self.consent,
            formats: vec![self.format],
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if !self.consent {
            return Err("voice requires --consent to send audio to the selected provider".into());
        }
        self.request().validate()
    }
}

pub async fn run(options: Options) -> Result<(), String> {
    options.validate()?;
    let (mut tx, mut rx) = control::owner_channel(OPEN_TIMEOUT).await?;
    let hello = attach::exchange_hello(&mut tx, &mut rx, None, Default::default()).await?;
    if !matches!(hello.phase, ServerPhase::Ready | ServerPhase::Reloading) {
        return Err("local server is not ready for voice".into());
    }
    session(
        &options,
        tx,
        rx,
        || devices::open(&options),
        tokio::signal::ctrl_c(),
    )
    .await
}

async fn send(tx: &mut BoxWireSink, request: Request) -> Result<(), String> {
    timeout(Duration::from_secs(2), tx.send(Wire::Voice { request }))
        .await
        .map_err(|_| "voice send timed out")?
        .map_err(|_| "voice connection lost".into())
}

async fn receive(rx: &mut BoxWireStream) -> Result<Event, String> {
    match rx.next().await {
        Some(Ok(WireFrame::Wire(Wire::VoiceEvent { event }))) => match event {
            Event::Error { code }
                if code.len() <= 64
                    && code.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') =>
            {
                Err(format!("voice session failed ({code})"))
            }
            Event::Error { .. } => Err("voice session failed".into()),
            event => Ok(event),
        },
        Some(Ok(_)) => Err("unexpected frame on the voice connection".into()),
        _ => Err("voice connection lost".into()),
    }
}

enum Stop {
    Ended,
    Interrupt,
    Cancel,
}

async fn session(
    options: &Options,
    mut tx: BoxWireSink,
    mut rx: BoxWireStream,
    open: impl FnOnce() -> io::Result<devices::Devices>,
    cancel: impl Future<Output = io::Result<()>>,
) -> Result<(), String> {
    options.validate()?;
    let stop = tokio::select! {
        biased;
        signal = cancel => {
            signal.map_err(|e| format!("cannot listen for voice cancellation: {e}"))?;
            Stop::Cancel
        }
        result = async {
            send(&mut tx, options.request()).await?;
            let ready = timeout(OPEN_TIMEOUT, receive(&mut rx)).await
                .map_err(|_| "voice negotiation timed out")??;
            if ready != (Event::Ready { format: options.format }) {
                return Err("voice provider did not accept the requested PCM format".into());
            }
            let devices = open().map_err(|e| format!("cannot open voice streams: {e}"))?;
            stream(options, &mut tx, &mut rx, devices).await
        } => result?,
    };
    // The select drops capture and playback before any termination traffic.
    // A stalled peer cannot delay release or route a late frame to the sink.
    let request = match stop {
        Stop::Ended => return Ok(()),
        Stop::Interrupt => Request::Interrupt,
        Stop::Cancel => Request::Cancel,
    };
    let _ = timeout(Duration::from_millis(250), send(&mut tx, request)).await;
    match stop {
        Stop::Cancel => Err("voice cancelled".into()),
        _ => Ok(()),
    }
}

async fn stream(
    options: &Options,
    tx: &mut BoxWireSink,
    rx: &mut BoxWireStream,
    (mut capture, mut playback): devices::Devices,
) -> Result<Stop, String> {
    let mut input = vec![0; options.format.frame_bytes()];
    let mut filled = 0;
    let mut input_seq = 0;
    let mut awaiting_ack = false;
    let mut finished = false;
    let mut next_read = Instant::now();
    let mut output = Vec::new();
    let mut written = 0;
    let mut output_seq = 0;
    let mut next_write = Instant::now();
    let mut deadline = Instant::now() + IDLE_TIMEOUT;

    loop {
        // Poll IPC even when either device stalls. Retain byte offsets across
        // select iterations to allow input and output to progress independently.
        tokio::select! {
            biased;
            _ = sleep_until(deadline) => return Err("voice session timed out".into()),
            event = receive(rx) => {
                deadline = Instant::now() + IDLE_TIMEOUT;
                match event? {
                    Event::Ack { seq } if awaiting_ack && seq == input_seq => {
                        awaiting_ack = false;
                        input_seq += 1;
                    }
                    Event::Audio { seq, pcm } if output.is_empty() && seq == output_seq => {
                        output = decode(options.format, &pcm)?;
                        written = 0;
                    }
                    Event::Ended if finished && output.is_empty() => return Ok(Stop::Ended),
                    _ => return Err("out-of-order voice event".into()),
                }
            }
            result = async {
                if next_write > Instant::now() {
                    sleep_until(next_write).await;
                }
                while written < output.len() {
                    let n = playback.write(&output[written..]).await?;
                    if n == 0 {
                        return Err(io::ErrorKind::WriteZero.into());
                    }
                    written += n;
                }
                playback.flush().await
            }, if !output.is_empty() => {
                result.map_err(|e| format!("voice playback failed: {e}"))?;
                output.clear();
                if options.interrupt_after.is_some_and(|n| n.get() == output_seq + 1) {
                    return Ok(Stop::Interrupt);
                }
                send(tx, Request::Played { seq: output_seq }).await?;
                output_seq += 1;
                next_write = next_frame(next_write);
            }
            result = async {
                if next_read > Instant::now() {
                    sleep_until(next_read).await;
                }
                capture.read(&mut input[filled..]).await
            }, if !finished && !awaiting_ack => {
                let count = result.map_err(|e| format!("voice capture failed: {e}"))?;
                if count == 0 {
                    if filled != 0 {
                        return Err("voice input ended with a partial 20 ms frame".into());
                    }
                    send(tx, Request::Finish).await?;
                    finished = true;
                } else {
                    filled += count;
                    if filled == input.len() {
                        send(tx, Request::Audio { seq: input_seq, pcm: encode(&input) }).await?;
                        awaiting_ack = true;
                        next_read = next_frame(next_read);
                        filled = 0;
                    }
                }
            }
        }
    }
}

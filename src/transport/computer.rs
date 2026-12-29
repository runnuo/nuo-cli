//! A private, connection-scoped form. Commands come only from the owner.
//! Proposed text and the rendered canvas are never parsed as input.
use super::{BoxWireSink, BoxWireStream, ServerPhase, Wire, WireFrame, attach, control};
use futures::{SinkExt, StreamExt};
use nuo_protocol::computer::{Action, Event, HEIGHT, Request, State, Surface, WIDTH};
use std::{
    collections::BTreeSet,
    fs::File,
    io::{self, BufRead, Read, Write},
    path::PathBuf,
    time::Duration,
};
use tokio::{
    sync::mpsc,
    time::{Instant, timeout},
};

#[cfg(test)]
mod tests;

const MAX_FILE: u64 = 16 * 1024;
const INVALID: &str = "invalid computer session event";
const DISCONNECT: &str = "computer connection lost";
const IO_TIMEOUT: Duration = Duration::from_secs(10);
const MANUAL: &str = "Manual control. Use click ID, text ID VALUE or finish.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    pub provider: String,
    pub consent: bool,
    pub surface: PathBuf,
    pub observe: Vec<String>,
    pub operate: Vec<String>,
}

impl Options {
    pub fn validate(&self) -> Result<(), String> {
        if !self.consent {
            return Err("computer requires --consent for this provider".into());
        }
        let valid = |id: &str| id.len() <= 64 && nuo_protocol::is_valid_provider_id(id);
        if !valid(&self.provider) || self.observe.is_empty() {
            return Err("computer requires a provider and at least one --observe ID".into());
        }
        for selection in [&self.observe, &self.operate] {
            if selection.len() > usize::from(HEIGHT)
                || selection
                    .iter()
                    .enumerate()
                    .any(|(i, id)| !valid(id) || selection[..i].contains(id))
            {
                return Err("computer needs distinct, valid control IDs in each list".into());
            }
        }
        if !self.operate.iter().all(|id| self.observe.contains(id)) {
            return Err("each --operate ID must also have --observe".into());
        }
        Ok(())
    }

    fn open(&self) -> Result<Request, String> {
        self.validate()?;
        let error = "expected a regular computer form file up to 16 KiB";
        let metadata = self.surface.symlink_metadata().map_err(|_| error)?;
        if !metadata.is_file() || metadata.len() > MAX_FILE {
            return Err(error.into());
        }
        let mut bytes = Vec::new();
        File::open(&self.surface)
            .map_err(|_| error)?
            .take(MAX_FILE + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| error)?;
        if bytes.len() as u64 > MAX_FILE
            || bytes.iter().find(|b| !b.is_ascii_whitespace()) != Some(&b'{')
        {
            return Err(error.into());
        }
        // A serde diagnostic may quote private content from the input.
        let surface = serde_json::from_slice(&bytes).map_err(|_| "invalid computer form JSON")?;
        let open = Request::Open {
            provider: self.provider.clone(),
            consent: self.consent,
            surface,
            observe: self.observe.clone(),
            operate: self.operate.clone(),
        };
        open.validate()?;
        Ok(open)
    }
}

/// One bounded, process-local reader. A blocked terminal must never keep a
/// Tokio worker (or runtime shutdown) waiting when the owner link closes.
fn commands() -> Result<mpsc::Receiver<String>, String> {
    let (tx, rx) = mpsc::channel(1);
    std::thread::Builder::new()
        .name("computer-input".into())
        .spawn(move || {
            let mut input = io::stdin().lock();
            loop {
                let mut line = String::new();
                if input.by_ref().take(512).read_line(&mut line).is_err() || !line.ends_with('\n') {
                    break;
                }
                line.pop();
                if line.ends_with('\r') {
                    line.pop();
                }
                if tx.blocking_send(line).is_err() {
                    break;
                }
            }
        })
        .map_err(|_| "cannot read computer commands")?;
    Ok(rx)
}

pub async fn run(options: Options) -> Result<String, String> {
    let open = options.open()?;
    tokio::select! {
        biased;
        _ = tokio::signal::ctrl_c() => Err("computer session cancelled".into()),
        result = async {
            let (mut tx, mut rx) = control::owner_channel(IO_TIMEOUT).await?;
            let hello = attach::exchange_hello(&mut tx, &mut rx, None, Default::default()).await
                .map_err(|_| "computer handshake failed, check the local server version")?;
            if !matches!(hello.phase, ServerPhase::Ready | ServerPhase::Reloading) {
                return Err("local server is not ready for computer use".into());
            }
            let final_form = session(open, tx, rx, commands()?, io::stderr()).await?;
            serde_json::to_string(&final_form).map_err(|_| "cannot encode final form".into())
        } => result,
    }
}

async fn send(tx: &mut BoxWireSink, request: Request) -> Result<(), String> {
    timeout(IO_TIMEOUT, tx.send(Wire::Computer { request }))
        .await
        .map_err(|_| "computer request timed out")?
        .map_err(|_| DISCONNECT.into())
}

async fn session(
    open: Request,
    mut tx: BoxWireSink,
    mut rx: BoxWireStream,
    mut input: mpsc::Receiver<String>,
    mut output: impl Write,
) -> Result<Surface, String> {
    open.validate()?;
    let Request::Open {
        provider,
        surface,
        observe,
        operate,
        ..
    } = &open
    else {
        return Err(INVALID.into());
    };
    let mut form = Form::new(surface.clone(), operate.clone());
    writeln!(output, "Local form {}   Provider {}\nObserve {}\nOperate {}\n{}\nUse takeover or finish at any time. Ctrl+C disconnects.",
        surface.id, provider, observe.join(", "), operate.join(", "), form.canvas())
        .map_err(|_| "cannot display form")?;
    send(&mut tx, open).await?;
    let mut pending_line = None;
    loop {
        let waiting = form.waiting();
        tokio::select! {
            biased;
            message = rx.next() => {
                let event = match message {
                    Some(Ok(WireFrame::Wire(Wire::ComputerEvent { event }))) => event,
                    Some(Ok(_)) => return Err(INVALID.into()),
                    _ => return Err(DISCONNECT.into()),
                };
                match form.event(event)? {
                    Update::Done => return Ok(form.surface),
                    Update::Show(display) => writeln!(output, "{display}").map_err(|_| "cannot display form")?,
                    Update::Ignore => {}
                }
            }
            _ = tokio::time::sleep(IO_TIMEOUT), if waiting => return Err("computer response timed out".into()),
            // Keep listening for EOF during takeover and manual operations.
            // A final `finish` may be the last line of a closed pipe.
            line = input.recv(), if pending_line.is_none() && form.phase != Phase::Finishing => {
                pending_line = Some(line.ok_or("computer input closed")?);
            }
        }
        if !form.waiting()
            && let Some(line) = pending_line.take()
        {
            if let Some(request) = form.command(&line) {
                send(&mut tx, request).await?;
            } else {
                writeln!(
                    output,
                    "Command refused. Use the current ticket, takeover or finish."
                )
                .map_err(|_| "cannot display form")?;
            }
        }
    }
}

enum Update {
    Show(String),
    Ignore,
    Done,
}

#[derive(PartialEq, Eq)]
enum Phase {
    Automatic,
    TakingOver,
    Manual,
    Finishing,
}

struct Review {
    ticket: String,
    until: Instant,
    result: Surface,
}

struct Form {
    surface: Surface,
    operate: Vec<String>,
    phase: Phase,
    review: Option<Review>,
    // Keep the complete predicted state. Even an authorized action must not
    // change other fields, labels, rows or the identity of the form.
    expected: Option<Surface>,
    seen: BTreeSet<String>,
}

impl Form {
    fn new(surface: Surface, operate: Vec<String>) -> Self {
        Self {
            surface,
            operate,
            phase: Phase::Automatic,
            review: None,
            expected: None,
            seen: BTreeSet::new(),
        }
    }

    fn waiting(&self) -> bool {
        match self.phase {
            Phase::TakingOver | Phase::Finishing => true,
            Phase::Manual => self.expected.is_some(),
            Phase::Automatic => false, // A takeover can also follow an in-flight approval.
        }
    }

    fn canvas(&self) -> String {
        let mut rows = vec![String::new(); usize::from(HEIGHT)];
        let mut legend = String::new();
        for control in &self.surface.controls {
            let label = &control.label;
            rows[usize::from(control.row)] = match &control.state {
                State::Checkbox(value) => format!("[{}] {label}", if *value { 'x' } else { ' ' }),
                State::Text(value) => format!("    {label:<24} |{value:<40}|"),
            };
            legend.push_str(&format!(" {}={}", control.row, control.id));
        }
        let mut display = format!("Rows{legend}");
        for (row, line) in rows.iter().enumerate() {
            display.push_str(&format!(
                "\n{row:02}|{line:<width$}|",
                width = usize::from(WIDTH)
            ));
        }
        display
    }

    fn command(&mut self, line: &str) -> Option<Request> {
        if self.waiting() {
            return None;
        }
        if line == "finish" {
            self.phase = Phase::Finishing;
            self.review = None;
            return Some(Request::Finish);
        }
        if self.phase == Phase::Automatic {
            if line == "takeover" {
                self.phase = Phase::TakingOver;
                self.review = None;
                return Some(Request::Takeover);
            }
            let ticket = line.strip_prefix("approve ")?;
            let review = self.review.as_ref()?;
            if ticket != review.ticket || Instant::now() >= review.until {
                return None;
            }
            let review = self.review.take()?;
            self.expected = Some(review.result);
            return Some(Request::Approve {
                ticket: review.ticket,
            });
        }
        let operation = if let Some(id) = line.strip_prefix("click ") {
            let control = self.surface.controls.iter().find(|c| c.id == id)?;
            Action::Click {
                target: id.into(),
                x: 1,
                y: control.row,
            }
        } else {
            let (id, text) = line.strip_prefix("text ")?.split_once(' ')?;
            Action::SetText {
                target: id.into(),
                text: text.into(),
            }
        };
        self.expected = Some(self.predict(&operation).ok()?);
        Some(Request::Manual { operation })
    }

    fn predict(&self, operation: &Action) -> Result<Surface, String> {
        let mut result = self.surface.clone();
        result.apply(operation).map_err(|_| INVALID)?;
        Ok(result)
    }

    fn event(&mut self, event: Event) -> Result<Update, String> {
        match event {
            Event::Review { .. } if matches!(self.phase, Phase::Finishing | Phase::TakingOver) => {
                // A proposal may have crossed the stop signal on the wire.
                Ok(Update::Ignore)
            }
            Event::Review {
                ticket,
                operation,
                ttl_ms,
            } if self.phase == Phase::Automatic => self.propose(ticket, operation, ttl_ms),
            Event::Applied { surface } if self.expected.as_ref() == Some(&surface) => {
                self.expected = None;
                self.surface = surface;
                Ok(Update::Show(self.canvas()))
            }
            // A stop can cancel the server's final recheck after approval.
            // Only Applied may advance the last confirmed snapshot.
            Event::TakenOver { surface }
                if self.phase == Phase::TakingOver && self.surface == surface =>
            {
                self.expected = None;
                self.phase = Phase::Manual;
                Ok(Update::Show(MANUAL.into()))
            }
            Event::Ended { surface }
                if self.surface == surface
                    && (self.phase == Phase::Finishing
                        || self.phase == Phase::Automatic
                            && self.expected.is_none()
                            && self.review.is_none()) =>
            {
                Ok(Update::Done)
            }
            Event::Error { code } => Err(match code.as_str() {
                "denied" => "computer provider permission missing or revoked",
                "timeout" => "computer session timed out",
                "busy" => "computer service is busy",
                "provider_unavailable" => "computer provider unavailable",
                _ => "computer session refused",
            }
            .into()),
            _ => Err(INVALID.into()),
        }
    }

    fn propose(
        &mut self,
        ticket: String,
        operation: Action,
        ttl_ms: u64,
    ) -> Result<Update, String> {
        if self.review.is_some()
            || self.expected.is_some()
            || !(1..=30_000).contains(&ttl_ms)
            || !self.operate.iter().any(|id| id == operation.target())
            || self.seen.len() >= 32
            || ticket.len() != 36
            || !self.seen.insert(ticket.clone())
        {
            return Err(INVALID.into());
        }
        Request::Approve {
            ticket: ticket.clone(),
        }
        .validate()
        .map_err(|_| INVALID)?;
        let result = self.predict(&operation)?;
        let target = self
            .surface
            .controls
            .iter()
            .find(|c| c.id == operation.target())
            .ok_or(INVALID)?;
        let detail = match operation {
            Action::Click { x, y, .. } => format!("toggle checkbox at ({x}, {y})"),
            Action::SetText { text, .. } => format!("set text to {text:?}"),
        };
        let display = format!(
            "LOCAL REVIEW   form={}   control={}   row={}\nProposed change | {detail}\nValid for up to {ttl_ms} ms. Type this exact line to consent, or use takeover or finish.\napprove {ticket}",
            self.surface.id, target.id, target.row
        );
        self.review = Some(Review {
            ticket,
            until: Instant::now() + Duration::from_millis(ttl_ms),
            result,
        });
        Ok(Update::Show(display))
    }
}

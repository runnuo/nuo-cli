//! Loop coordination facts: the *only* state the event loop shares with
//! producers that run outside it.
//!
//! Wire translation runs **inside** the event loop (see
//! [`crate::shell::event_loop::link`]), so the loop needs no mirror of `App`
//! for it: it reads `App` directly when it translates. What remains here is
//! genuinely cross-task:
//!
//! - [`UiRuntime::mutations`] — the ordered, bounded inbox on which the
//!   connection supervisor (link lifecycle and connection handoff), control
//!   verbs and blocking tasks deliver work to the loop.
//! - [`UiRuntime::dirty`] / [`UiRuntime::dirty_notify`] — the redraw
//!   flag/wakeup pair: an out-of-loop producer flips the flag and notifies so
//!   the loop's `select!` wakes immediately instead of waiting for its poll
//!   interval.
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{SystemTime, UNIX_EPOCH};

pub(crate) fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or_default()
}

#[derive(Clone)]
pub struct UiRuntime {
    pub dirty: Arc<AtomicBool>,
    pub dirty_notify: Arc<tokio::sync::Notify>,
    /// The loop inbox's sink, for producers outside the loop (supervisor link
    /// lifecycle, control-verb receipts, blocking tasks).
    pub(crate) mutations: crate::shell::event_loop::mutations::MutationSink,
}

impl UiRuntime {
    #[cfg(test)]
    pub fn minimal_for_test() -> Self {
        let (tx, _rx) =
            tokio::sync::mpsc::channel::<crate::shell::event_loop::mutations::LoopInput>(16);
        Self {
            dirty: Arc::new(AtomicBool::new(false)),
            dirty_notify: Arc::new(tokio::sync::Notify::new()),
            mutations: crate::shell::event_loop::mutations::MutationSink::new(tx),
        }
    }
}

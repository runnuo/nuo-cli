//! Client continuity across an in-place `/restart`.
//!
//! Cold CLI launches are deliberately stateless: every bare `nuo` starts clean
//! on a fresh thread unless the user explicitly asks to resume (`-t <id>`,
//! `nuo attach`, `--resume`). Only an in-place `/restart` — where the exiting
//! process replaces its own image — hands its open tabs to the successor via a
//! one-shot [`handoff::Handoff`] ticket.
//!
//! # Execution safety (`[INV-CONT-06]`)
//!
//! Nothing in this module ever dispatches work. Restoring a handoff ticket is a
//! read-only subscribe: the server keeps (or stopped) running the rounds it
//! owns, and resuming an interrupted one stays an explicit user action against
//! the `RetryPoint` the recovery path already records.

pub mod handoff;

pub use handoff::{Handoff, MAX_HANDOFF_AGE, MAX_ORPHAN_AGE};

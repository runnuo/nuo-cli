//! Wire-frame translators (pure, synchronous).
//!
//! Each translator consumes frames from one of a connection's inbound streams
//! and produces `AppMutation`s. They own no task and no channel: the event
//! loop owns the state, drains the outbox and applies the mutations in the
//! same pass ( [`crate::shell::event_loop::link`] ).

pub(crate) mod monitor;
pub(crate) mod response;

pub(crate) use monitor::{MonitorFold, translate_link_event};
pub(crate) use response::{TranslateFacts, TranslatorInit, TranslatorState};

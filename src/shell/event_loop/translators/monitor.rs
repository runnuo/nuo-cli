//! Server-event folding: turns the connection's `MonitorEvent` and `LinkEvent`
//! streams into `AppMutation`s for both local and `--remote` clients
//! ( `[INV-SRVPHASE-04]`).
//!
//! Folding is synchronous. The only state is the hosted-thread row cache that
//! a monitor snapshot seeds; the event loop owns it per connection and applies
//! the produced mutations in the same pass.

use nuo_protocol::MonitoredThread;

use crate::shell::{client, event_loop};

/// The connection's hosted-thread row cache.
#[derive(Default)]
pub(crate) struct MonitorFold {
    rows: Vec<MonitoredThread>,
}

impl MonitorFold {
    /// Fold one monitor event, appending the mutations it implies.
    pub(crate) fn handle(
        &mut self,
        event: nuo_protocol::MonitorEvent,
        out: &mut Vec<event_loop::AppMutation>,
    ) {
        let mut rows_changed = false;
        match event {
            nuo_protocol::MonitorEvent::Snapshot(snap) => {
                self.rows = snap.threads;
                rows_changed = true;
                out.push(event_loop::AppMutation::ServerPhase(snap.server_phase));
                out.push(event_loop::AppMutation::PersistenceHealth(
                    snap.persistence_health,
                ));
            }
            nuo_protocol::MonitorEvent::ServerPhaseChanged(phase) => {
                out.push(event_loop::AppMutation::ServerPhase(phase));
            }
            nuo_protocol::MonitorEvent::ThreadAdded(row)
            | nuo_protocol::MonitorEvent::ThreadUpdated(row) => {
                crate::monitor_rows::upsert_session_row(&mut self.rows, row);
                rows_changed = true;
            }
            nuo_protocol::MonitorEvent::ThreadRemoved { thread_id } => {
                self.rows.retain(|r| r.id != thread_id);
                rows_changed = true;
            }
            nuo_protocol::MonitorEvent::TaskUpdated(_)
            | nuo_protocol::MonitorEvent::TaskRemoved { .. } => {}
            nuo_protocol::MonitorEvent::PersistenceHealth { health } => {
                out.push(event_loop::AppMutation::PersistenceHealth(
                    (!health.is_healthy()).then_some(health),
                ));
            }
        }
        if rows_changed {
            out.push(event_loop::AppMutation::HostSessions(self.rows.clone()));
        }
    }
}

/// Translate one link-level event (`SubscribeRefused`, `PickRequired`) into
/// the mutation that discloses it (`[INV-ATTACH-01]`).
pub(crate) fn translate_link_event(event: client::LinkEvent) -> event_loop::AppMutation {
    match event {
        client::LinkEvent::SubscribeRefused(error) => {
            event_loop::AppMutation::SubscribeRefused(error)
        }
        client::LinkEvent::PickRequired(threads) => event_loop::AppMutation::PickRequired(threads),
    }
}

//! Human-in-the-loop and subagent event handling.

use nuo_protocol::RoundEvent;
use nuo_view::phase::Phase;

use super::{E, M, TranslatorState};

impl TranslatorState {
    /// Human-in-the-loop requests and nested subagent events.
    pub(super) fn handle_interaction_event(&mut self, session_id: String, event: RoundEvent) {
        match event {
            RoundEvent::SubagentStep {
                parent_call_id,
                event,
            } => {
                // Full-duplex: a subagent's permission
                // broker or `ask_user` request bubbles up nested
                // under this `parent_call_id`; the reply is tagged
                // for down-routing into the child.
                match &event {
                    nuo_protocol::SubagentEvent::PermissionRequest(req) => {
                        self.emit(M::QueuePermission {
                            thread_id: session_id.clone(),
                            request: req.clone(),
                            parent_call_id: Some(parent_call_id.clone()),
                        });

                        self.chrome(
                            &session_id,
                            crate::shell::event_loop::mutations::ChromeEdit::ActivityFolded(
                                Phase::AwaitingUser,
                            ),
                        );
                    }
                    nuo_protocol::SubagentEvent::UserQuestionRequest(req) => {
                        self.emit(M::QueueQuestion {
                            thread_id: session_id.clone(),
                            request: req.clone(),
                            parent_call_id: Some(parent_call_id.clone()),
                        });

                        self.chrome(
                            &session_id,
                            crate::shell::event_loop::mutations::ChromeEdit::ActivityFolded(
                                Phase::AwaitingUser,
                            ),
                        );
                    }
                    _ => {}
                }
                self.transcript(
                    &session_id,
                    E::SubagentEvent {
                        parent_call_id,
                        event,
                    },
                );
            }
            RoundEvent::PermissionRequest(request) => {
                // Bound to the thread that asked: the sheet surfaces in that
                // thread's tab, and a background thread's request marks its
                // tab instead of taking the foreground ( `[INV-ASK-01]`).
                self.emit(M::QueuePermission {
                    thread_id: session_id.clone(),
                    request,
                    parent_call_id: None,
                });

                self.chrome(
                    &session_id,
                    crate::shell::event_loop::mutations::ChromeEdit::ActivityFolded(
                        Phase::AwaitingUser,
                    ),
                );
            }
            RoundEvent::UserQuestionRequest(request) => {
                self.emit(M::QueueQuestion {
                    thread_id: session_id.clone(),
                    request,
                    parent_call_id: None,
                });

                self.chrome(
                    &session_id,
                    crate::shell::event_loop::mutations::ChromeEdit::ActivityFolded(
                        Phase::AwaitingUser,
                    ),
                );
            }
            RoundEvent::StdinRequest(request) => {
                self.emit(M::QueueInput {
                    thread_id: session_id.clone(),
                    request,
                });

                self.chrome(
                    &session_id,
                    crate::shell::event_loop::mutations::ChromeEdit::ActivityFolded(
                        Phase::AwaitingUser,
                    ),
                );
            }
            _ => {}
        }
    }
}

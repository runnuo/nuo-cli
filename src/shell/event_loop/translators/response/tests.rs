//! Characterization tests for the synchronous response translator.
//!
//! These pin what the translator *emits* (the mutation sequence) before the
//! applier runs, so a structural change in how translation is owned cannot
//! silently alter wire semantics.

use std::sync::LazyLock;

use nuo_protocol::{
    AgentResponse, ConnectStatus, RoundEvent, RoundScope, ThreadPhase, ThreadPhaseUpdate,
};

use crate::shell::event_loop::AppMutation;
use crate::shell::event_loop::mutations::{ChromeEdit, TranscriptEdit};
use nuo_view::phase::Phase;

use super::{TranslateFacts, TranslatorInit, TranslatorState};

fn state_with(init: TranslatorInit) -> TranslatorState {
    TranslatorState::new(init)
}

fn state() -> TranslatorState {
    state_with(TranslatorInit::default())
}

fn facts_for(viewed_session_id: &'static str) -> TranslateFacts<'static> {
    static DEFAULT: LazyLock<nuo_view::tui_config::TuiConfig> = LazyLock::new(Default::default);
    TranslateFacts {
        tui_config: &DEFAULT,
        viewed_session_id,
        awaiting_oauth_add: false,
    }
}

fn session_round(thread_id: &str, event: RoundEvent) -> AgentResponse {
    AgentResponse::Round {
        thread_id: thread_id.to_string(),
        scope: RoundScope::Session { event },
    }
}

#[test]
fn a_steer_miss_becomes_the_composer_restore_mutation() {
    let mut state = state();
    state.handle(
        session_round(
            "t1",
            RoundEvent::SteerUnavailable {
                input_id: "in-1".to_string(),
            },
        ),
        &facts_for("t1"),
    );
    let out = state.take_outbox();
    assert_eq!(out.len(), 1);
    assert!(matches!(
        &out[0],
        AppMutation::SteerMissed { session_id, input_id }
            if session_id == "t1" && input_id == "in-1"
    ));
    assert!(
        state.take_outbox().is_empty(),
        "take_outbox drains: a mutation is applied exactly once"
    );
}

#[test]
fn a_stream_delta_emits_the_phase_then_the_transcript_edit() {
    let mut state = state();
    // A turn-scoped delta carries its position; `transcript_turn` is 1-indexed
    // over the wire's 0-indexed turn.
    state.handle(
        AgentResponse::Round {
            thread_id: "t1".to_string(),
            scope: RoundScope::Turn {
                context: nuo_protocol::TurnContext::new(3, 0, 1_234),
                event: RoundEvent::StreamDelta("tok".to_string()),
            },
        },
        &facts_for("t1"),
    );
    let out = state.take_outbox();
    assert_eq!(out.len(), 2, "phase first, then the transcript edit");
    assert!(matches!(
        &out[0],
        AppMutation::ChromeEdit {
            thread_id: Some(thread),
            edit: ChromeEdit::PhaseOnly(Some(Phase::Answering)),
        } if thread == "t1"
    ));
    assert!(matches!(
        &out[1],
        AppMutation::Transcript {
            thread_id: Some(thread),
            edit: TranscriptEdit::StreamTextDelta {
                round: Some(3),
                turn: Some(1),
                delta,
                ..
            },
        } if thread == "t1" && delta == "tok"
    ));
}

#[test]
fn a_session_switch_retires_the_previous_threads_trailing_frames() {
    let mut state = state();
    state.handle(
        AgentResponse::ConversationCleared {
            previous_id: "old".to_string(),
            thread_id: "new".to_string(),
        },
        &facts_for("new"),
    );
    let cleared = state.take_outbox();
    assert_eq!(
        cleared.len(),
        4,
        "Clear, SetRoundCount, ClearContextTokens and LiveSession, in that order"
    );
    assert!(matches!(
        cleared[0],
        AppMutation::Transcript {
            edit: TranscriptEdit::Clear,
            ..
        }
    ));
    assert!(matches!(
        cleared[3],
        AppMutation::LiveSession { ref previous_id, ref next_id }
            if previous_id == "old" && next_id == "new"
    ));

    // Trailing frames from the retired generation are dropped.
    state.handle(
        session_round(
            "old",
            RoundEvent::SteerUnavailable {
                input_id: "late".to_string(),
            },
        ),
        &facts_for("new"),
    );
    assert!(state.take_outbox().is_empty());

    // The new live session's frames are delivered.
    state.handle(
        session_round(
            "new",
            RoundEvent::SteerUnavailable {
                input_id: "live".to_string(),
            },
        ),
        &facts_for("new"),
    );
    assert_eq!(state.take_outbox().len(), 1);
}

#[test]
fn the_oauth_add_flow_suppresses_the_duplicate_transcript_disclosure() {
    let pending = || {
        AgentResponse::ConnectStatus(ConnectStatus::Pending {
            provider: "acme".to_string(),
            // An empty URL keeps the browser launcher out of the test.
            url: String::new(),
            user_code: String::new(),
            message: "finish in the browser".to_string(),
        })
    };

    let mut in_add_flow = state();
    in_add_flow.handle(
        pending(),
        &TranslateFacts {
            awaiting_oauth_add: true,
            ..facts_for("t1")
        },
    );
    let out = in_add_flow.take_outbox();
    assert_eq!(
        out.len(),
        1,
        "the add-flow modal already shows the URL; the transcript notice is suppressed"
    );
    assert!(matches!(&out[0], AppMutation::Oauth(_)));

    let mut reconnect = state();
    reconnect.handle(pending(), &facts_for("t1"));
    let out = reconnect.take_outbox();
    assert_eq!(
        out.len(),
        2,
        "the reconnect flow discloses the URL in the transcript"
    );
    assert!(matches!(&out[0], AppMutation::Oauth(_)));
    assert!(matches!(&out[1], AppMutation::NoticeDisclosure(_)));
}

#[test]
fn on_demand_replies_are_scoped_to_the_viewed_session() {
    let report = || AgentResponse::TokenUsageReport {
        thread_id: "t1".to_string(),
        report: Default::default(),
    };
    let mut state = state();
    state.handle(report(), &facts_for("t2"));
    assert!(
        state.take_outbox().is_empty(),
        "a reply that raced a session switch must not populate the modal"
    );
    state.handle(report(), &facts_for("t1"));
    assert_eq!(state.take_outbox().len(), 1);
}

#[test]
fn the_init_seeds_the_live_sessions_attribution() {
    let mut state = state_with(TranslatorInit {
        provider: "acme".to_string(),
        model: "acme-1".to_string(),
        round_count: 4,
        live_session: "s1".to_string(),
    });
    state.handle(
        session_round("s1", RoundEvent::Text("hello".to_string())),
        &facts_for("s1"),
    );
    let out = state.take_outbox();
    let message = out
        .iter()
        .find_map(|mutation| match mutation {
            AppMutation::Transcript {
                edit: TranscriptEdit::Append { message, .. },
                ..
            } => Some(message),
            _ => None,
        })
        .expect("a Text event appends a transcript row");
    assert_eq!(message.raw, "hello");
    assert_eq!(message.provider.as_deref(), Some("acme"));
    assert_eq!(message.model.as_deref(), Some("acme-1"));
}

#[test]
fn a_server_exit_becomes_the_quit_mutation() {
    let mut state = state();
    state.handle(AgentResponse::Exit, &facts_for("t1"));
    let out = state.take_outbox();
    assert!(matches!(out.as_slice(), [AppMutation::Quit]));
}

#[test]
fn a_thread_phase_update_is_projected_as_a_session_phase() {
    let mut state = state();
    state.handle(
        AgentResponse::ThreadPhase(ThreadPhaseUpdate {
            thread_id: "t1".to_string(),
            phase: ThreadPhase::Ready,
        }),
        &facts_for("t1"),
    );
    let out = state.take_outbox();
    assert_eq!(out.len(), 1);
    assert!(matches!(
        &out[0],
        AppMutation::SessionPhase {
            thread_id: Some(thread),
            phase: ThreadPhase::Ready,
        } if thread == "t1"
    ));
}

#[test]
fn background_hydration_cannot_replace_a_different_threads_display_catalog() {
    let mut state = state();
    let facts = facts_for("foreground");
    for (id, verb) in [("foreground", "Inspect"), ("background", "Preview")] {
        let snapshot = serde_json::from_value(serde_json::json!({
            "thread_id": id,
            "round_counter": 0,
            "messages": [],
            "provider": "demo",
            "model": "demo",
            "tool_display": {"custom": {"verb": verb, "category":"diff",
                "ui":{"contract":"demo.links@1","extensions":{"cli":id}}}}
        }))
        .unwrap();
        state.handle(AgentResponse::ThreadSnapshot(snapshot), &facts);
    }
    let out = state.take_outbox();
    for id in ["foreground", "background"] {
        assert!(out.iter().any(|m| matches!(m,
            AppMutation::ToolRecommendations{thread_id,entries}
            if thread_id==id && entries.len()==1 && entries[0].extensions["cli"]==id
        )));
    }

    for (id, expected) in [("foreground", "Inspect"), ("background", "Preview")] {
        state.handle(
            AgentResponse::Round {
                thread_id: id.into(),
                scope: RoundScope::Turn {
                    context: nuo_protocol::TurnContext::new(1, 0, 100),
                    event: RoundEvent::ToolCallStarted {
                        id: "call".into(),
                        name: "custom".into(),
                    },
                },
            },
            &facts,
        );
        let out = state.take_outbox();
        assert!(out.iter().any(|m| matches!(
            m,
            AppMutation::Transcript {
                edit: TranscriptEdit::ToolStepUpsert { message },
                ..
            } if message.tool_step_summary().as_deref() == Some(&format!("{expected} (receiving input)"))
        )));
    }
}

#[test]
fn history_rebuild_uses_current_preferences_and_persisted_semantics() {
    use nuo_protocol::{Message, Role, ToolCall, ToolOutput};
    let mut state = state();
    let call = ToolCall {
        id: "call".into(),
        name: "unknown".into(),
        arguments: "{}".into(),
    };
    let output = ToolOutput::Patch {
        path: "example.rs".into(),
        op: nuo_protocol::PatchOp::Edit,
        old: "a".into(),
        new: "b".into(),
        start_line: 1,
        warnings: vec![],
    };
    let mut assistant = Message::new(Role::Assistant, "");
    assistant.tool_calls = Some(vec![call.clone()]);
    let mut result = Message::tool_result(&call, "[unknown result]:\nupdated");
    result.ui_view = output.to_ui_view();
    let mut config = nuo_view::tui_config::TuiConfig::default();
    for expanded in [true, false] {
        config.default_expanded.insert("diff".into(), expanded);
        state.handle(
            AgentResponse::ConversationReplaced {
                previous_id: "thread".into(),
                thread_id: "thread".into(),
                messages: vec![assistant.clone(), result.clone()],
                commands: vec![],
                round_interrupts: vec![],
            },
            &TranslateFacts {
                tui_config: &config,
                ..facts_for("thread")
            },
        );
        let out = state.take_outbox();
        let step = out
            .iter()
            .find_map(|m| match m {
                AppMutation::Transcript {
                    edit: TranscriptEdit::ReplaceAll { messages },
                    ..
                } => messages.first(),
                _ => None,
            })
            .expect("restored step");
        assert_eq!(step.tool_step_expanded(), Some(expanded));
        let mut diffs = Vec::new();
        step.visit_diffs(|path, _, old, new| diffs.push(format!("{path} {old} {new}")));
        assert_eq!(diffs, ["example.rs a b"]);
    }
}

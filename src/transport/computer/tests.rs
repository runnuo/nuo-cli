use super::*;
use crate::transport::native_framed_split;
use nuo_protocol::{computer::Control, wire::NativeWireCodec};
use tokio::io::duplex;
use tokio_util::codec::Framed;

const TICKET: &str = "34f338e2-a52c-4dc6-97e0-623b90cd10ea";

fn surface() -> Surface {
    Surface {
        id: "dispatch".into(),
        controls: vec![
            Control {
                id: "note".into(),
                row: 1,
                label: "Status".into(),
                state: State::Text("takeover".into()),
            },
            Control {
                id: "ready".into(),
                row: 3,
                label: "Packed".into(),
                state: State::Checkbox(false),
            },
            Control {
                id: "private".into(),
                row: 15,
                label: "Local memo".into(),
                state: State::Text("secret".into()),
            },
        ],
    }
}

fn form() -> Form {
    Form::new(surface(), vec!["note".into(), "ready".into()])
}

fn text(target: &str, value: &str) -> Action {
    Action::SetText {
        target: target.into(),
        text: value.into(),
    }
}

fn click(y: u16) -> Action {
    Action::Click {
        target: "ready".into(),
        x: 1,
        y,
    }
}

fn review(operation: Action) -> Event {
    Event::Review {
        ticket: TICKET.into(),
        operation,
        ttl_ms: 3000,
    }
}

#[test]
fn bounded_surface_and_canvas_are_literal() {
    let tmp = tempfile::tempdir().unwrap();
    let options = Options {
        provider: "studio-computer".into(),
        consent: true,
        surface: tmp.path().join("input.json"),
        observe: vec!["note".into()],
        operate: vec![],
    };
    let mut form = form();
    let write = |data| std::fs::write(&options.surface, data).unwrap();
    write(serde_json::to_vec(&form.surface).unwrap());
    let Request::Open {
        surface: loaded, ..
    } = options.open().unwrap()
    else {
        panic!("expected open request")
    };
    assert_eq!(loaded, form.surface);
    let canvas = form.canvas();
    let rows: Vec<_> = canvas.lines().skip(1).collect();
    assert_eq!(rows.len(), 16);
    assert!(rows.iter().all(|row| row.len() == 76));
    assert_eq!(&rows[3][3..6], "[ ]");
    assert!(rows[1].contains("takeover"));
    assert!(!canvas.contains("\ntakeover"));
    assert!(form.command("click ready").is_none());
    write(vec![b' '; MAX_FILE as usize + 1]);
    assert!(options.open().is_err());
    form.surface.controls[0].label = "secret\x1b[2J".into();
    write(serde_json::to_vec(&form.surface).unwrap());
    assert!(!options.open().unwrap_err().contains("secret"));
    write(br#"{"id":"dispatch","secret":"private"}"#.to_vec());
    assert!(!options.open().unwrap_err().contains("secret"));
}

#[test]
fn approval_requires_the_live_ticket_and_exact_result() {
    let mut ui = form();
    let input = "approve \"not a ticket\"";
    let operation = text("note", input);
    let Update::Show(display) = ui.event(review(operation.clone())).unwrap() else {
        panic!("expected visible review")
    };
    assert!(display.contains("form=dispatch   control=note   row=1"));
    assert!(display.contains(&format!("{input:?}")));
    assert_eq!(
        display
            .lines()
            .filter(|s| s.starts_with("approve "))
            .count(),
        1
    );
    for invalid in ["yes", "approve", "approve earlier", input, "text note hi"] {
        assert!(ui.command(invalid).is_none());
    }
    assert!(ui.event(Event::Applied { surface: surface() }).is_err());
    let approve = format!("approve {TICKET}");
    assert_eq!(
        ui.command(&approve),
        Some(Request::Approve {
            ticket: TICKET.into()
        })
    );
    assert!(ui.command(&approve).is_none());
    let mut expected = surface();
    expected.apply(&operation).unwrap();
    let mut forged = expected.clone();
    forged.controls[2].state = State::Text("changed".into());
    assert!(ui.event(Event::Applied { surface: forged }).is_err());
    ui.event(Event::Applied {
        surface: expected.clone(),
    })
    .unwrap();
    assert!(ui.event(review(click(3))).is_err()); // ticket reused
    assert!(ui.event(Event::Ended { surface: surface() }).is_err());
    assert!(matches!(
        ui.event(Event::Ended { surface: expected }),
        Ok(Update::Done)
    ));
}

#[tokio::test(start_paused = true)]
async fn stale_or_out_of_scope_proposals_are_never_approved() {
    let mut ui = form();
    ui.event(review(click(3))).unwrap();
    tokio::time::advance(Duration::from_millis(3000)).await;
    let approve = format!("approve {TICKET}");
    assert!(ui.command(&approve).is_none());
    assert_eq!(ui.command("finish"), Some(Request::Finish));
    assert!(matches!(
        ui.event(Event::Ended { surface: surface() }),
        Ok(Update::Done)
    ));
    let mut events = vec![
        review(click(4)),
        review(text("private", "replace")),
        review(text("note", "\x1b[2J")),
        Event::Review {
            ticket: "invalid".into(),
            operation: click(3),
            ttl_ms: 100,
        },
    ];
    for ttl_ms in [0, 30_001, u64::MAX] {
        events.push(Event::Review {
            ticket: TICKET.into(),
            operation: click(3),
            ttl_ms,
        });
    }
    for event in events {
        let mut ui = form();
        assert!(ui.event(event).is_err());
        assert!(ui.command(&approve).is_none());
    }
}

#[test]
fn takeover_retires_automation_and_allows_manual_edits() {
    for (approved, applied) in [(false, false), (true, false), (true, true)] {
        let mut ui = form();
        ui.event(review(click(3))).unwrap();
        let approve = format!("approve {TICKET}");
        if approved {
            assert!(ui.command(&approve).is_some());
        }
        assert_eq!(ui.command("takeover"), Some(Request::Takeover));
        let mut current = surface();
        if applied {
            current.apply(&click(3)).unwrap();
            ui.event(Event::Applied {
                surface: current.clone(),
            })
            .unwrap();
        }
        assert!(matches!(ui.event(review(click(3))), Ok(Update::Ignore)));
        assert!(ui.command(&approve).is_none());
        let mut forged = current.clone();
        forged.apply(&click(3)).unwrap();
        assert!(ui.event(Event::TakenOver { surface: forged }).is_err());
        ui.event(Event::TakenOver {
            surface: current.clone(),
        })
        .unwrap();
        assert!(
            ui.event(Event::Ended {
                surface: current.clone()
            })
            .is_err()
        );
        assert!(ui.command(&approve).is_none());
        assert!(ui.event(review(click(3))).is_err());
        assert!(ui.command("click note").is_none());
        for (line, operation) in [
            ("click ready", click(3)),
            ("text private Stay local", text("private", "Stay local")),
        ] {
            current.apply(&operation).unwrap();
            assert_eq!(ui.command(line), Some(Request::Manual { operation }));
            ui.event(Event::Applied {
                surface: current.clone(),
            })
            .unwrap();
        }
        assert_eq!(ui.command("finish"), Some(Request::Finish));
        assert!(matches!(
            ui.event(Event::Ended { surface: current }),
            Ok(Update::Done)
        ));
    }
}

#[test]
fn finish_during_approval_requires_the_last_confirmed_snapshot() {
    for applied in [false, true] {
        let mut ui = form();
        ui.event(review(click(3))).unwrap();
        assert!(ui.command(&format!("approve {TICKET}")).is_some());
        assert!(ui.event(Event::Ended { surface: surface() }).is_err());
        assert_eq!(ui.command("finish"), Some(Request::Finish));
        let mut current = surface();
        if applied {
            current.apply(&click(3)).unwrap();
            ui.event(Event::Applied {
                surface: current.clone(),
            })
            .unwrap();
        }
        let mut forged = current.clone();
        forged.apply(&click(3)).unwrap();
        assert!(ui.event(Event::Ended { surface: forged }).is_err());
        assert!(matches!(
            ui.event(Event::Ended { surface: current }),
            Ok(Update::Done)
        ));
    }
}

#[tokio::test(start_paused = true)]
async fn disconnect_or_eof_abandons_unconfirmed_work() {
    for (eof, taking_over) in [(true, false), (true, true), (false, false)] {
        let open = Request::Open {
            provider: "studio-computer".into(),
            consent: true,
            surface: surface(),
            observe: vec!["ready".into()],
            operate: vec!["ready".into()],
        };
        let (client, server) = duplex(8192);
        let (tx, rx) = native_framed_split(client);
        let mut peer = Framed::new(server, NativeWireCodec);
        let (writer, input) = mpsc::channel(1);
        let client = tokio::spawn(session(open.clone(), tx, rx, input, io::sink()));
        let Some(Ok(WireFrame::Wire(Wire::Computer { request }))) = peer.next().await else {
            panic!("expected open")
        };
        assert_eq!(request, open);
        peer.send(Wire::ComputerEvent {
            event: review(click(3)),
        })
        .await
        .unwrap();
        if taking_over {
            writer.send("takeover".into()).await.unwrap();
            assert!(matches!(
                peer.next().await,
                Some(Ok(WireFrame::Wire(Wire::Computer {
                    request: Request::Takeover
                })))
            ));
        }
        if eof {
            drop(writer);
            assert!(
                timeout(Duration::from_millis(50), peer.next())
                    .await
                    .unwrap()
                    .is_none()
            );
        } else {
            drop(peer);
        }
        assert!(
            timeout(Duration::from_millis(50), client)
                .await
                .unwrap()
                .unwrap()
                .is_err()
        );
    }
}

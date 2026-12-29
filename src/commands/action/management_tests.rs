use super::{change_output_at, parse_change};
use nuo_protocol::plugin::management::Change;
use nuo_protocol::workflow::{Choice, HumanWait};
use serde_json::json;

fn words(args: &[&str]) -> Vec<String> {
    args.iter().copied().map(String::from).collect()
}

#[test]
fn management_requires_exact_wait_arguments() {
    for invalid in [
        &["answer", "--set", "wait=id"][..],
        &["answer", "--set", "choice=Yes"],
        &["answer", "--set", "wait=id", "--set", "choice="],
        &[
            "answer",
            "--set",
            "wait=id",
            "--set",
            "choice=Yes",
            "--set",
            "choice=No",
        ],
        &[
            "answer",
            "--set",
            "wait=id",
            "--set",
            "choice=Yes",
            "--set",
            "extra=1",
        ],
        &["cancel-wait"],
        &["cancel-wait", "--set", "wait=id", "--set", "choice=Yes"],
        &[
            "cancel-wait",
            "--set",
            "wait=id",
            "--apply",
            "a",
            "--apply",
            "b",
        ],
        &["resume", "--set", "wait=id"],
    ] {
        let args = [words(&["audit"]), words(invalid)].concat();
        assert!(parse_change(&args).is_err(), "{args:?}");
    }
    let edit = parse_change(&words(&[
        "audit",
        "edit",
        "--set",
        "plan.human_wait_secs=60",
    ]))
    .unwrap();
    assert_eq!(edit.values["plan.human_wait_secs"], "60");
    assert!(
        nuo_protocol::plugin::inputs::POLICY_FIELDS
            .iter()
            .any(|(key, _)| *key == "plan.human_wait_secs")
    );
}

#[test]
fn management_binds_wait_preview_and_rejects_stale_responses() {
    let wait = HumanWait::new(
        "Which branch?".into(),
        None,
        ["A = 1", "B"]
            .map(|label| Choice {
                label: label.into(),
                description: None,
            })
            .into(),
        "2026-12-01T12:00:00Z".parse().unwrap(),
        "2026-12-01T12:01:00Z".parse().unwrap(),
    )
    .unwrap();
    let token = "a".repeat(64);
    let change_output = |request: &super::WorkflowChange, payload, json| {
        change_output_at(request, payload, json, wait.issued_at)
    };
    for (op, name, risk) in [
        (Change::Answer, "answer", "Further work may incur charges."),
        (
            Change::CancelWait,
            "cancel-wait",
            "Existing charges remain.",
        ),
    ] {
        let mut args = words(&["audit", name, "--set", &format!("wait={}", wait.id)]);
        if op == Change::Answer {
            args.extend(words(&["--set", "choice=A = 1"]));
        }
        let request = parse_change(&args).unwrap();
        assert_eq!(request.operation, op);
        let mut payload = json!({
            "request": request, "wait": wait, "digest":"b".repeat(64), "current":"",
            "defaults":{}, "history":[], "notices":[], "applied":false, "confirm":token,
            "runtime":{
                "state":"waiting", "attempts":1,
                "usage":{"tasks":0,"requests":0,"tokens":0,"cost_nano_usd":0,
                         "incomplete":false,"recent_tasks":[]}
            }
        });
        let text = change_output(&request, payload.to_string(), false).unwrap();
        assert!(text.contains("Which branch?") && text.contains(&wait.id));
        assert!(text.find(risk).unwrap() < text.find(&format!("--apply {token}")).unwrap());
        assert_eq!(text.contains("Send \"A = 1\""), op == Change::Answer);
        let raw = serde_json::to_string_pretty(&payload).unwrap();
        assert_eq!(change_output(&request, raw.clone(), true).unwrap(), raw);
        let mut stale = payload.clone();
        stale["wait"]["id"] = json!(uuid::Uuid::new_v4().to_string());
        assert!(change_output(&request, stale.to_string(), false).is_err());
        stale = payload.clone();
        stale["request"]["schedule"] = json!("different");
        assert!(change_output(&request, stale.to_string(), true).is_err());
        if op == Change::Answer {
            stale = payload.clone();
            stale["request"]["values"]["choice"] = json!("B");
            assert!(change_output(&request, stale.to_string(), false).is_err());
        }
        args.extend(words(&["--apply", &token]));
        let apply = parse_change(&args).unwrap();
        assert_eq!(apply.confirm.as_deref(), Some(token.as_str()));
        assert_eq!(apply.values, request.values);
        assert!(change_output(&apply, payload.to_string(), false).is_err());
        payload["applied"] = json!(true);
        payload["confirm"] = json!(null);
        payload["wait"] = json!(null);
        let text = change_output(&apply, payload.to_string(), false).unwrap();
        assert!(text.contains("applied to audit") && !text.contains("--apply"));
    }
}

#[test]
fn viewing_a_closed_question_never_offers_a_reply_or_an_apply_token() {
    use nuo_protocol::workflow::Timestamp;
    let start = Timestamp::UNIX_EPOCH;
    let end = Timestamp::from_second(60).unwrap();
    let wait = HumanWait::new(
        "Keep draft?".into(),
        None,
        ["Keep", "Discard"]
            .map(|label| Choice {
                label: label.into(),
                description: None,
            })
            .into(),
        start,
        end,
    )
    .unwrap();
    let view = parse_change(&words(&["draft"])).unwrap();
    let mut payload = json!({
        "request": view, "wait": wait, "digest":"b".repeat(64), "current":"",
        "defaults":{}, "history":[], "notices":[], "applied":false,
        "runtime":{"state":"waiting","attempts":1,
            "usage":{"tasks":0,"requests":0,"tokens":0,"cost_nano_usd":0,"incomplete":false,"recent_tasks":[]}}
    });
    let open = change_output_at(&view, payload.to_string(), false, start).unwrap();
    assert!(open.contains("answer --set") && open.contains("cancel-wait"));
    let closed = change_output_at(&view, payload.to_string(), false, end).unwrap();
    assert!(
        closed.contains("no longer open") && !closed.contains("--set"),
        "{closed}"
    );
    payload["runtime"]["state"] = json!("finished");
    let finished = change_output_at(&view, payload.to_string(), false, start).unwrap();
    assert!(!finished.contains("--set"));
    payload["confirm"] = json!("a".repeat(64));
    for json in [false, true] {
        assert!(change_output_at(&view, payload.to_string(), json, start).is_err());
    }
}

#[test]
fn submit_form_requires_unique_scoped_fields_and_a_live_preview() {
    let request = words(&[
        "orders",
        "submit-form",
        "--set",
        "wait=id",
        "--set",
        "field.note=Q=1",
    ]);
    assert_eq!(parse_change(&request).unwrap().values["field.note"], "Q=1");
    for extra in [
        "choice=publish",
        "field.note=again",
        "plan.every_secs=1",
        "field.=key",
        "field.bad.key=0",
        "field.tag=\n",
    ] {
        let mut invalid = request.clone();
        invalid.extend(words(&["--set", extra]));
        assert!(parse_change(&invalid).is_err());
    }
    assert!(parse_change(&request[..4]).is_err());
    let start = nuo_protocol::workflow::Timestamp::UNIX_EPOCH;
    let end = nuo_protocol::workflow::Timestamp::from_second(60).unwrap();
    let wait = HumanWait::new_form(
        "Enter the team".into(),
        None,
        vec![nuo_protocol::workflow::FormField::Text {
            key: "team".into(),
            label: "Team".into(),
            max_bytes: 48,
        }],
        start,
        end,
    )
    .unwrap();
    let view = parse_change(&words(&["orders"])).unwrap();
    let payload=json!({
        "request": view, "wait": wait, "digest":"b".repeat(64), "current":"",
        "defaults":{}, "history":[], "notices":[], "applied":false,
        "runtime":{"state":"waiting","attempts":1,
            "usage":{"tasks":0,"requests":0,"tokens":0,"cost_nano_usd":0,"incomplete":false,"recent_tasks":[]}}
    }).to_string();
    let open = super::change_output_at(&view, payload.clone(), false, start).unwrap();
    assert!(open.contains(&format!(
        "submit-form --set wait={} --set field.team=VALUE",
        wait.id
    )));
    assert!(!open.contains("choice=LABEL"));
    let expired = super::change_output_at(&view, payload, false, end).unwrap();
    assert!(expired.contains("no longer open") && !expired.contains("submit-form"));
}

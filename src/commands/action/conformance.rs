//! Run the owner response formatters against vectors and live installation receipts.
use super::{Timestamp, WorkflowSetup, change_output_at, parse_change, setup_output};
use serde_json::{Value, json};
use std::path::PathBuf;

fn installed(name: &str) -> Value {
    let dir = std::env::var_os("NUO_TEST_CLIENT_EVIDENCE").expect("client evidence directory");
    let raw = std::fs::read(PathBuf::from(dir).join(name)).unwrap();
    serde_json::from_slice(&raw).unwrap()
}

#[test]
#[ignore = "requires NUO_TEST_CLIENT_EVIDENCE from an installed workflow"]
fn installed_workflow_setup_receipts() {
    let receipts = installed("setup.json");
    let ready = &receipts["ready"];
    let request: WorkflowSetup = serde_json::from_value(ready["request"].clone()).unwrap();
    assert_eq!(receipts["revision"]["manifest"]["id"], "human-review");
    assert_eq!(receipts["revision"]["digest"], request.digest);
    assert_eq!(request.schedule, "draft");
    let expires: Timestamp = serde_json::from_value(ready["confirm_expires_at"].clone()).unwrap();
    // Replay relative to the capture so a slow build cannot age out a valid preview.
    let now = Timestamp::from_second(expires.as_second() - 1).unwrap();
    let token = ready["confirm"].as_str().unwrap();
    let render = |request: &WorkflowSetup, reply: &Value| {
        let raw = serde_json::to_string_pretty(reply).unwrap();
        assert_eq!(setup_output(request, raw.clone(), true, now).unwrap(), raw);
        setup_output(request, raw, false, now).unwrap()
    };
    let text = render(&request, ready);
    assert!(text.starts_with("ABI 4 · "));
    assert!(text.contains("Manual trigger · draft run EVENT_ID"));
    assert!(text.contains("New server-wide spawn grants · explore"));
    assert!(text.contains(&format!("Repeat with --apply {token} ")));

    let mut legacy = ready.clone();
    let fields = legacy.as_object_mut().unwrap();
    fields.remove("execution");
    fields.remove("confirm_expires_at");
    legacy["confirm"] = json!("c".repeat(64));
    let text = render(&request, &legacy);
    assert!(!text.contains("ABI ") && text.contains("Repeat with --apply"));

    let missing = &receipts["missing"];
    let other = serde_json::from_value(missing["request"].clone()).unwrap();
    let text = render(&other, missing);
    assert!(text.contains("Parent thread missing.") && !text.contains("--apply"));
    for (delegation, message) in [
        (json!({"state":"pending"}), "is changing"),
        (
            json!({"state":"missing","package":"reader"}),
            "Missing delegated tool grant",
        ),
    ] {
        let mut blocked = ready.clone();
        blocked["readiness"]["issues"] = json!([{
            "code":"session_tool","agent":"explore","tool":"lookup","delegation":delegation
        }]);
        for json in [false, true] {
            assert!(setup_output(&request, blocked.to_string(), json, now).is_err());
        }
        blocked["confirm"] = Value::Null;
        blocked["confirm_expires_at"] = Value::Null;
        let text = render(&request, &blocked);
        assert!(
            text.contains(message) && !text.contains("--apply"),
            "{text}"
        );
    }

    let apply = WorkflowSetup {
        confirm: Some(token.to_owned()),
        ..request.clone()
    };
    let applied = &receipts["applied"];
    let text = render(&apply, applied);
    assert!(text.contains("Created. Check with nuo action --inspect draft"));
    assert!(!text.contains("--apply"));
    for json in [false, true] {
        assert!(setup_output(&request, ready.to_string(), json, expires).is_err());
        assert!(setup_output(&other, ready.to_string(), json, now).is_err());
        assert!(setup_output(&apply, ready.to_string(), json, now).is_err());
        assert!(setup_output(&request, applied.to_string(), json, now).is_err());
    }
}

#[test]
#[ignore = "requires NUO_TEST_CLIENT_EVIDENCE from an installed workflow"]
fn installed_workflow_answer_receipts() {
    let receipts = installed("answer.json");
    let status = &receipts["status"];
    let preview = &receipts["preview"];
    let applied = &receipts["applied"];
    let wait: nuo_protocol::workflow::HumanWait =
        serde_json::from_value(status["wait"].clone()).unwrap();
    let now = wait.issued_at;
    assert_eq!(
        status["digest"],
        installed("setup.json")["revision"]["digest"]
    );
    assert_eq!(preview["wait"], status["wait"]);
    let view = parse_change(&["draft".into()]).unwrap();
    let text = change_output_at(&view, status.to_string(), false, now).unwrap();
    assert!(text.contains("Mock research report") && text.contains(&wait.id));
    assert!(text.contains("Choice | Keep") && text.contains("Choice | Discard"));
    let mut args = vec![
        "draft".into(),
        "answer".into(),
        "--set".into(),
        format!("wait={}", wait.id),
        "--set".into(),
        "choice=Keep".into(),
    ];
    let request = parse_change(&args).unwrap();
    let token = preview["confirm"].as_str().unwrap();
    let raw = serde_json::to_string_pretty(preview).unwrap();
    assert_eq!(
        change_output_at(&request, raw.clone(), true, now).unwrap(),
        raw
    );
    let text = change_output_at(&request, raw, false, now).unwrap();
    let before = text
        .split_once(&format!("Repeat with --apply {token} "))
        .unwrap()
        .0;
    assert!(before.contains("Send \"Keep\"") && before.contains("Further work may incur charges."));
    args.extend(["--apply".into(), token.to_owned()]);
    let apply = parse_change(&args).unwrap();
    for json in [false, true] {
        for (pointer, value) in [
            ("/request/values/choice", "Discard"),
            ("/request/schedule", "other"),
            ("/wait/id", "00000000-0000-4000-8000-000000000001"),
            ("/runtime/state", "finished"),
        ] {
            let mut stale = preview.clone();
            *stale.pointer_mut(pointer).unwrap() = Value::from(value);
            assert!(
                change_output_at(&request, stale.to_string(), json, now).is_err(),
                "{pointer}"
            );
        }
        assert!(change_output_at(&request, preview.to_string(), json, wait.expires_at).is_err());
        assert!(change_output_at(&apply, preview.to_string(), json, now).is_err());
        assert!(change_output_at(&request, applied.to_string(), json, now).is_err());
        assert!(change_output_at(&view, preview.to_string(), json, now).is_err());
    }
    let text = change_output_at(&apply, applied.to_string(), false, now).unwrap();
    assert!(text.contains("Answer applied to draft.") && !text.contains("--apply"));
    let text = change_output_at(&view, receipts["after"].to_string(), false, now).unwrap();
    assert!(!text.contains("answer --set") && !text.contains("--apply"));
}

#[test]
#[ignore = "requires nuo-lib conformance vectors"]
fn workflow_review_compatibility() {
    let file = std::env::var_os("NUO_CONFORMANCE_FIXTURES")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../nuo-lib/crates/nuo-conformance/vectors")
        })
        .join("review_compatibility.json");
    let bytes = std::fs::read(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
    let suite: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(suite["version"], 1);
    assert_eq!(suite["suite"], "review_compatibility");
    let cases = suite["cases"].as_array().unwrap();
    assert!(!cases.is_empty());
    for case in cases {
        let id = case["id"].as_str().unwrap();
        let input = &case["input"];
        let expected = &case["expected"];
        let raw = serde_json::to_string_pretty(input).unwrap();
        let mut request: WorkflowSetup = serde_json::from_value(input["request"].clone()).unwrap();
        if input["applied"] == true {
            // Applied replies omit the token from the original owner request.
            request.confirm = Some("c".repeat(64));
        }
        let output = |json| setup_output(&request, raw.clone(), json, Timestamp::UNIX_EPOCH);
        let text = output(false).unwrap();
        assert_eq!(output(true).unwrap(), raw, "{id}");
        for fragment in expected["lines"].as_array().unwrap() {
            assert!(text.contains(fragment.as_str().unwrap()), "{id}: {text}");
        }
        if let Some(abi) = expected.get("abi").unwrap().as_u64() {
            assert!(text.starts_with(&format!("ABI {abi} · ")), "{id}: {text}");
            if abi == 4 {
                assert!(text.contains("JSON up to 16 KiB"), "{id}: {text}");
            }
        } else {
            assert!(!text.contains("ABI "), "{id}: {text}");
        }
        if expected["can_apply"].as_bool().unwrap() {
            let token = input["confirm"].as_str().unwrap();
            assert!(
                text.contains(&format!("Repeat with --apply {token} ")),
                "{id}: {text}"
            );
        } else {
            assert!(!text.contains("--apply"), "{id}: {text}");
        }
        assert_eq!(
            text.contains("Created. Check with nuo action --inspect "),
            input["applied"].as_bool().unwrap(),
            "{id}"
        );
    }
}

#[test]
#[ignore = "requires nuo-lib conformance vectors"]
fn form_submission() {
    let dir = std::env::var_os("NUO_CONFORMANCE_FIXTURES")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../nuo-lib/crates/nuo-conformance/vectors")
        });
    let suite: Value =
        serde_json::from_slice(&std::fs::read(dir.join("form_submission.json")).unwrap()).unwrap();
    assert_eq!(suite["version"], 1);
    assert_eq!(suite["suite"], "form_submission");
    let cases = suite["cases"].as_array().unwrap();
    assert!(!cases.is_empty());
    for case in cases {
        let input = &case["input"];
        let id = &case["id"];
        let now = serde_json::from_value(input["now"].clone()).unwrap();
        let expected = case["expected"]["accepted"].as_bool().unwrap();
        let request: super::WorkflowChange =
            serde_json::from_value(input["request"].clone()).unwrap();
        let mut args = vec![request.schedule.clone(), "submit-form".to_string()];
        for (key, value) in &request.values {
            args.extend(["--set".to_string(), format!("{key}={value}")]);
        }
        let raw = serde_json::to_string_pretty(&input["review"]).unwrap();
        let result = |json| -> Result<String, Box<dyn std::error::Error>> {
            let parsed = super::parse_change(&args)?;
            assert_eq!(parsed, request, "{id}");
            super::change_output_at(&parsed, raw.clone(), json, now)
        };
        let text = result(false);
        let json = result(true);
        assert_eq!(text.is_ok(), expected, "{id}: {text:?}");
        assert_eq!(json.is_ok(), expected, "{id}");
        if expected {
            let text = text.unwrap();
            assert_eq!(json.unwrap(), raw, "{id}");
            let apply = text.find("Repeat with --apply").unwrap();
            for line in case["expected"]["lines"].as_array().unwrap() {
                assert!(
                    text[..apply].contains(line.as_str().unwrap()),
                    "{id}: {text}"
                );
            }
        }
    }
}

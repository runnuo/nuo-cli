//! The server owns action discovery and validation. No plugin code runs here.
use nuo::transport::extension_action;
use nuo_protocol::plugin::bundle::{Binding, Operation, UiView};
use nuo_protocol::plugin::management::{Change, ChangeReview, WorkflowChange};
use nuo_protocol::plugin::setup::{SetupReview, WorkflowSetup};
use nuo_protocol::workflow::Timestamp;

#[cfg(test)]
mod conformance;
#[cfg(test)]
mod management_tests;

pub async fn run(args: Vec<String>, json: bool) -> Result<(), Box<dyn std::error::Error>> {
    let (remote, words) = match args.as_slice() {
        [flag, addr, words @ ..] if flag == "--remote" => {
            (Some(nuo::transport::parse_remote(addr, None)?), words)
        }
        words => (None, words),
    };
    if let [flag, args @ ..] = words
        && flag == "--setup"
    {
        if remote.is_some() {
            return Err("workflow setup requires local IPC".into());
        }
        return setup(args, json).await;
    }
    if let [flag, args @ ..] = words
        && flag == "--manage"
    {
        if remote.is_some() {
            return Err("management requires local IPC".into());
        }
        return manage(args, json).await;
    }
    if let [flag, args @ ..] = words
        && matches!(flag.as_str(), "--history" | "--diff" | "--export")
    {
        if remote.is_some() {
            return Err("workflow history requires local IPC".into());
        }
        return history(flag, args, json).await;
    }
    let catalog = extension_action(remote.as_ref(), None).await?;
    let bindings: Vec<Binding> = serde_json::from_str(&catalog)?;
    match words {
        [] | [_] if words.is_empty() || words[0] == "list" => {
            if json {
                println!("{catalog}");
                return Ok(());
            }
            for b in &bindings {
                let manifest = &b.revision.manifest;
                if let Some(description) = &manifest.description {
                    println!(
                        "{} · {} — {}",
                        manifest.name,
                        manifest.version,
                        description.replace(char::is_control, " ")
                    );
                }
                if let Some(runtime) = &b.runtime {
                    println!("{} · {}", b.schedule, runtime.summary());
                }
                println!("  {}", manifest.orchestration.execution().summary());
                for a in b.available() {
                    let suffix = if a.operation == Operation::Trigger {
                        " EVENT_ID"
                    } else {
                        ""
                    };
                    println!(
                        "{} {}{}\t{} · {}",
                        b.schedule, a.id, suffix, b.revision.manifest.name, a.title
                    );
                }
            }
        }
        [flag, plan] if flag == "--inspect" => {
            let b = bindings
                .iter()
                .find(|b| &b.schedule == plan)
                .ok_or("unknown plan")?;
            let runtime = b
                .runtime
                .as_ref()
                .ok_or("runtime diagnostics require a compatible local server")?;
            if json {
                println!("{}", serde_json::to_string(b)?);
            } else {
                println!("{} · {}", b.schedule, runtime.summary());
                for line in b.revision.manifest.orchestration.execution().lines() {
                    println!("{line}");
                }
                for line in runtime.details() {
                    println!("{line}");
                }
                if runtime.signal_pending == Some(true) {
                    println!("A signal is already pending. Refresh before requesting more work.");
                    return Ok(());
                }
                if runtime
                    .readiness
                    .as_ref()
                    .is_some_and(|r| r.needs_attention())
                {
                    return Ok(());
                }
                for action in b.available().filter(|a| a.operation == Operation::Trigger) {
                    println!(
                        "Request a new run with nuo action {} {} EVENT_ID",
                        b.schedule, action.id
                    );
                }
            }
        }
        [plan, id] | [plan, id, _] => {
            let binding = bindings
                .iter()
                .find(|b| b.schedule == *plan)
                .ok_or("unknown plan")?;
            let action = binding
                .available()
                .find(|a| a.id == *id)
                .ok_or("action unavailable")?;
            let event = words.get(2).cloned();
            if event.is_some() != (action.operation == Operation::Trigger) {
                return Err("only run requests require an event ID".into());
            }
            let payload =
                extension_action(remote.as_ref(), Some(binding.invocation(action, event))).await?;
            let view: UiView = serde_json::from_str(&payload)?;
            println!("{}", if json { payload } else { view.fallback });
        }
        _ => {
            return Err(
                "expected list, --inspect PLAN, --setup ..., --manage PLAN ..., --history PLAN ..., --diff PLAN [FROM TO], --export PLAN ... or PLAN ACTION [EVENT_ID] [--json]".into(),
            );
        }
    }
    Ok(())
}

async fn setup(args: &[String], json: bool) -> Result<(), Box<dyn std::error::Error>> {
    use nuo::transport::owner_extension;
    use nuo_protocol::{ControlRequest, PluginInventory};
    if args.is_empty() {
        let inventory: PluginInventory =
            serde_json::from_str(&owner_extension(ControlRequest::QueryPluginInventory).await?)?;
        let choices: Vec<_> = inventory
            .bundles
            .into_iter()
            .filter(|r| r.manifest.setup_trigger().is_some())
            .collect();
        if json {
            println!("{}", serde_json::to_string(&choices)?);
        } else if choices.is_empty() {
            println!("No installed workflow with a preset and manual trigger.");
        } else {
            for (key, label) in nuo_protocol::plugin::inputs::POLICY_FIELDS {
                println!("  --set {key}=VALUE  {label}");
            }
            for r in choices {
                println!(
                    "{}  {} · {}",
                    r.digest,
                    r.manifest.name.replace(char::is_control, " "),
                    r.manifest.version
                );
                for line in r.manifest.orchestration.execution().lines() {
                    println!("  {line}");
                }
                for (key, label) in
                    nuo_protocol::plugin::inputs::fields(&r.manifest.inputs, &r.input_defaults)
                {
                    let value = r
                        .input_defaults
                        .get(&key)
                        .map(String::as_str)
                        .unwrap_or_default();
                    println!("  {key}={value}  {label}");
                }
            }
        }
        return Ok(());
    }
    let [digest, schedule, session, flags @ ..] = args else {
        return Err(
            "expected --setup DIGEST PLAN SESSION [--prompt TEXT] [--set KEY=VALUE]... [--apply REVIEW_ID]".into(),
        );
    };
    let mut request = WorkflowSetup {
        values: Default::default(),
        digest: digest.clone(),
        schedule: schedule.clone(),
        session: session.clone(),
        prompt: None,
        confirm: None,
    };
    for pair in flags.chunks(2) {
        let [flag, value] = pair else {
            return Err("missing setup option value".into());
        };
        match flag.as_str() {
            "--set" => {
                let (key, v) = value.split_once('=').ok_or("expected --set KEY=VALUE")?;
                if key.is_empty()
                    || v.is_empty()
                    || request.values.insert(key.into(), v.into()).is_some()
                {
                    return Err("invalid or duplicate input".into());
                }
            }
            "--prompt" if request.prompt.is_none() && !value.trim().is_empty() => {
                request.prompt = Some(value.clone())
            }
            "--apply" if request.confirm.is_none() && !value.trim().is_empty() => {
                request.confirm = Some(value.clone())
            }
            _ => return Err("invalid or duplicate setup option".into()),
        }
    }
    let payload = owner_extension(ControlRequest::SetupWorkflow {
        request: request.clone(),
    })
    .await?;
    println!(
        "{}",
        setup_output(&request, payload, json, Timestamp::now())?
    );
    Ok(())
}

fn setup_output(
    request: &WorkflowSetup,
    payload: String,
    json: bool,
    now: Timestamp,
) -> Result<String, Box<dyn std::error::Error>> {
    let review: SetupReview = serde_json::from_str(&payload)?;
    if !review.matches_reply_at(request, now) {
        return Err("workflow setup changed or expired, preview the plan again".into());
    }
    if json {
        return Ok(payload);
    }
    let mut lines = review.execution.map(|e| e.lines()).unwrap_or_default();
    lines.extend(
        review
            .lines()
            .into_iter()
            .map(|line| line.replace(char::is_control, " ")),
    );
    if let Some(token) = review.confirm {
        lines.push(format!(
            "Repeat with --apply {token} to create this plan and grant the listed agents server-wide."
        ));
    }
    if review.applied {
        lines.push(format!(
            "Created. Check with nuo action --inspect {} before running.",
            review.request.schedule
        ));
    }
    Ok(lines.join("\n"))
}

async fn manage(args: &[String], json: bool) -> Result<(), Box<dyn std::error::Error>> {
    let request = parse_change(args)?;
    let payload = nuo::transport::owner_extension(nuo_protocol::ControlRequest::ManageWorkflow {
        request: request.clone(),
    })
    .await?;
    println!("{}", change_output(&request, payload, json)?);
    Ok(())
}

fn parse_change(args: &[String]) -> Result<WorkflowChange, &'static str> {
    let [schedule, rest @ ..] = args else {
        return Err(
            "expected --manage PLAN [pause|edit|resume|archive|answer|submit-form|cancel-wait]",
        );
    };
    let (operation, flags) = match rest.split_first() {
        None => (Change::View, rest),
        Some((op, flags)) => (
            match op.as_str() {
                "pause" => Change::Pause,
                "edit" => Change::Edit,
                "resume" => Change::Resume,
                "archive" => Change::Archive,
                "answer" => Change::Answer,
                "submit-form" => Change::SubmitForm,
                "cancel-wait" => Change::CancelWait,
                _ => return Err("unknown workflow operation"),
            },
            flags,
        ),
    };
    let mut request = WorkflowChange {
        schedule: schedule.clone(),
        operation,
        values: Default::default(),
        confirm: None,
    };
    for pair in flags.chunks(2) {
        let [flag, value] = pair else {
            return Err("missing option value");
        };
        match flag.as_str() {
            "--set" if operation == Change::Edit || operation.is_wait() => {
                let (key, v) = value.split_once('=').ok_or("expected --set KEY=VALUE")?;
                if key.is_empty()
                    || v.is_empty()
                    || request.values.insert(key.into(), v.into()).is_some()
                {
                    return Err("invalid or duplicate input");
                }
            }
            "--apply"
                if operation != Change::View
                    && request.confirm.is_none()
                    && !value.trim().is_empty() =>
            {
                request.confirm = Some(value.clone())
            }
            _ => return Err("invalid workflow option"),
        }
    }
    let has = |key| {
        request
            .values
            .get(key)
            .is_some_and(|v| !v.trim().is_empty())
    };
    match operation {
        Change::Answer if request.values.len() != 2 || !has("wait") || !has("choice") => {
            Err("answer requires --set wait=ID --set choice=LABEL")
        }
        Change::SubmitForm
            if !has("wait")
                || !(2..=9).contains(&request.values.len())
                || request.values.iter().any(|(key, value)| {
                    key != "wait"
                        && (!key
                            .strip_prefix("field.")
                            .is_some_and(nuo_protocol::workflow::FormField::valid_key)
                            || value.len() > 512
                            || value.trim() != value
                            || value.chars().any(char::is_control))
                }) =>
        {
            Err("submit-form requires --set wait=ID and one --set field.KEY=VALUE per field")
        }
        Change::CancelWait if request.values.len() != 1 || !has("wait") => {
            Err("cancel-wait requires only --set wait=ID")
        }
        _ => Ok(request),
    }
}

fn change_output(
    request: &WorkflowChange,
    payload: String,
    json: bool,
) -> Result<String, Box<dyn std::error::Error>> {
    change_output_at(request, payload, json, Timestamp::now())
}

fn change_output_at(
    request: &WorkflowChange,
    payload: String,
    json: bool,
    now: Timestamp,
) -> Result<String, Box<dyn std::error::Error>> {
    let review: ChangeReview = serde_json::from_str(&payload)?;
    let operation = request.operation;
    let schedule = &request.schedule;
    if operation == Change::View
        && (review.request != *request || review.confirm.is_some() || review.applied)
    {
        return Err("unexpected workflow status, inspect the plan again".into());
    }
    if (operation.is_wait() || review.request.operation.is_wait())
        && !review.matches_wait_reply_at(request, now)
    {
        return Err("workflow wait changed, inspect the plan again before answering".into());
    }
    if json {
        return Ok(payload);
    }
    let mut lines = review.lines();
    if operation == Change::View
        && let Some(wait) = review.wait.as_ref().filter(|w| w.validate().is_ok())
    {
        if !wait.is_open(now)
            || review.runtime.state != nuo_protocol::plugin::runtime::WorkflowState::Waiting
        {
            let kind = if wait.is_form() { "form" } else { "question" };
            lines.push(format!(
                "This {kind} is no longer open. Refresh the workflow."
            ));
        } else {
            if wait.is_form() {
                lines.push("Review these values before submitting. The workflow will receive them and store them locally.".into());
                let keys = wait
                    .fields
                    .iter()
                    .map(|f| format!("--set field.{}=VALUE", f.key()))
                    .collect::<Vec<_>>()
                    .join(" ");
                lines.push(format!(
                    "Preview with submit-form --set wait={} {keys}",
                    wait.id
                ));
            } else {
                lines.push("Preview an answer with answer --set wait=ID --set choice=LABEL".into());
            }
            lines.push("Preview cancellation with cancel-wait --set wait=ID".into());
        }
    }
    if !review.applied
        && let Some(token) = &review.confirm
    {
        lines.extend(review.wait_notice());
        lines.push(format!(
            "Repeat with --apply {token} to confirm {operation:?}."
        ));
    }
    if review.applied {
        lines.push(format!("{operation:?} applied to {schedule}."));
    }
    Ok(lines
        .into_iter()
        .map(|line| line.replace(char::is_control, " "))
        .collect::<Vec<_>>()
        .join("\n"))
}

fn parse_status(raw: &str) -> Result<nuo_protocol::plugin::report::EvidenceStatus, String> {
    use nuo_protocol::plugin::report::EvidenceStatus;
    match raw {
        "verified" => Ok(EvidenceStatus::Verified),
        "reported" => Ok(EvidenceStatus::Reported),
        "conflict" => Ok(EvidenceStatus::Conflict),
        "expired" => Ok(EvidenceStatus::Expired),
        "truncated" => Ok(EvidenceStatus::Truncated),
        "unverified" => Ok(EvidenceStatus::Unverified),
        "missing" => Ok(EvidenceStatus::Missing),
        _ => Err(
            "invalid status; expected verified, reported, conflict, expired, truncated, unverified or missing"
                .into(),
        ),
    }
}

async fn history(
    flag: &str,
    args: &[String],
    json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    use nuo_protocol::{
        ControlRequest,
        plugin::history::{ExportFormat, HistoryOperation, HistoryQuery, HistoryResponse},
    };
    let [schedule, rest @ ..] = args else {
        return Err(format!("expected {flag} PLAN [OPTIONS]").into());
    };
    let mut out_path: Option<String> = None;
    let operation = match flag {
        "--history" => {
            let mut key = None;
            let mut status = None;
            let mut from_cycle = None;
            let mut to_cycle = None;
            let mut limit = None;
            for pair in rest.chunks(2) {
                let [opt, val] = pair else {
                    return Err("missing history option value".into());
                };
                match opt.as_str() {
                    "--key" if key.is_none() && !val.trim().is_empty() => key = Some(val.clone()),
                    "--status" if status.is_none() => status = Some(parse_status(val)?),
                    "--from" if from_cycle.is_none() => {
                        from_cycle = Some(val.parse::<u64>().map_err(|_| "invalid --from cycle")?)
                    }
                    "--to" if to_cycle.is_none() => {
                        to_cycle = Some(val.parse::<u64>().map_err(|_| "invalid --to cycle")?)
                    }
                    "--limit" if limit.is_none() => {
                        limit = Some(val.parse::<usize>().map_err(|_| "invalid --limit")?)
                    }
                    _ => return Err("invalid or duplicate history option".into()),
                }
            }
            HistoryOperation::Search {
                key,
                status,
                from_cycle,
                to_cycle,
                limit,
            }
        }
        "--diff" => match rest {
            [] => HistoryOperation::Diff {
                from_cycle: None,
                to_cycle: None,
            },
            [from, to] => HistoryOperation::Diff {
                from_cycle: Some(from.parse::<u64>().map_err(|_| "invalid FROM cycle")?),
                to_cycle: Some(to.parse::<u64>().map_err(|_| "invalid TO cycle")?),
            },
            _ => return Err("expected --diff PLAN [FROM TO]".into()),
        },
        "--export" => {
            let mut format = ExportFormat::Markdown;
            let mut format_set = false;
            let mut cycle = None;
            let mut from_cycle = None;
            let mut to_cycle = None;
            let mut verified_only = false;
            let mut iter = rest.iter();
            while let Some(opt) = iter.next() {
                match opt.as_str() {
                    "--verified-only" if !verified_only => {
                        verified_only = true;
                    }
                    "--format" if !format_set => {
                        let val = iter.next().ok_or("missing export option value")?;
                        format = match val.as_str() {
                            "markdown" | "md" => ExportFormat::Markdown,
                            "json" => ExportFormat::Json,
                            _ => return Err("invalid --format; expected markdown or json".into()),
                        };
                        format_set = true;
                    }
                    "--cycle" if cycle.is_none() => {
                        let val = iter.next().ok_or("missing export option value")?;
                        cycle = Some(val.parse::<u64>().map_err(|_| "invalid --cycle")?);
                    }
                    "--from" if from_cycle.is_none() => {
                        let val = iter.next().ok_or("missing export option value")?;
                        from_cycle = Some(val.parse::<u64>().map_err(|_| "invalid --from cycle")?);
                    }
                    "--to" if to_cycle.is_none() => {
                        let val = iter.next().ok_or("missing export option value")?;
                        to_cycle = Some(val.parse::<u64>().map_err(|_| "invalid --to cycle")?);
                    }
                    "--out" if out_path.is_none() => {
                        let val = iter.next().ok_or("missing export option value")?;
                        if val.trim().is_empty() {
                            return Err("invalid --out path".into());
                        }
                        out_path = Some(val.clone());
                    }
                    _ => return Err("invalid or duplicate export option".into()),
                }
            }
            HistoryOperation::Export {
                format,
                cycle,
                from_cycle,
                to_cycle,
                verified_only,
            }
        }
        _ => return Err("unknown history mode".into()),
    };
    let request = HistoryQuery {
        schedule: schedule.clone(),
        operation,
    };
    let payload =
        nuo::transport::owner_extension(ControlRequest::QueryWorkflowHistory { request }).await?;
    let response: HistoryResponse = serde_json::from_str(&payload)?;
    if let Some(path) = out_path {
        let export = response.export.as_ref().ok_or("missing export payload")?;
        std::fs::write(&path, &export.content)?;
        if json {
            println!("{payload}");
        } else {
            let suffix = if export.truncated {
                " · truncated"
            } else {
                ""
            };
            println!(
                "Exported {} cycles ({:?}){suffix} to {path} · redacted: {}",
                export.cycles.len(),
                export.format,
                export.redacted.join(", ")
            );
        }
        return Ok(());
    }
    if json {
        println!("{payload}");
    } else if let Some(export) = response.export {
        print!("{}", export.content);
        if !export.content.ends_with('\n') {
            println!();
        }
    } else {
        for line in response.lines() {
            println!("{}", line.replace(char::is_control, " "));
        }
    }
    Ok(())
}

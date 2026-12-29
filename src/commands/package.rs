//! Package discovery is client-side. Installation and receipt management
//! cross only the local owner IPC channel.
use std::{fmt::Write, path::Path};

use nuo_host::marketplace::{Catalog, Entry, Store, install};
use nuo_protocol::{
    BundleRequest, ControlRequest, SkillInstallTarget as Target, SkillPackageRequest as Skill,
    package::valid_id,
};
use serde_json::{Value, json};

pub const USAGE: &str = r#"
  nuo package list [QUERY] [--refresh]
  nuo package install ID [--apply PLAN] [SCOPE]
  nuo package skill list [SCOPE]
  nuo package skill install DIRECTORY [--apply PLAN] [SCOPE]
  nuo package skill uninstall NAME --apply DIGEST [SCOPE]
  nuo package bundle list
  nuo package bundle forget ID --apply DIGEST

Use --json with any command. Review the plan before adding --apply.
Applying a catalog plan installs the reviewed dependencies and approves
the native packages it lists. Forgetting a bundle preserves its members.
Skills default to your private user directory. SCOPE can be --shared,
--project DIR, --project DIR --shared, or --agent ID. Only skills use SCOPE.
Use the digest from the corresponding installed list to uninstall or forget.
"#;

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Catalog {
        query: String,
        refresh: bool,
    },
    Install {
        id: String,
        target: Target,
        apply: Option<String>,
    },
    Skill(Skill),
    Bundle(BundleRequest),
}

fn absolute(path: &Path) -> Result<String, String> {
    // Preserve the final path component. The server must be able to reject
    // a symbolic link at the selected skill directory.
    if path.as_os_str().is_empty() {
        return Err("empty package path".into());
    }
    std::path::absolute(path)
        .map_err(|error| error.to_string())?
        .into_os_string()
        .into_string()
        .map_err(|_| "package paths must be UTF-8".into())
}

pub fn parse(args: &[String], project: Option<&Path>) -> Result<Command, String> {
    let mut words = Vec::new();
    let mut shared = false;
    let mut refresh = false;
    let mut role = None;
    let mut apply = None;
    let mut args = args.iter().map(String::as_str);
    while let Some(word) = args.next() {
        match word {
            "--shared" if !shared => shared = true,
            "--refresh" if !refresh => refresh = true,
            "--agent" if role.is_none() => {
                role = Some(
                    args.next()
                        .filter(|id| valid_id(id))
                        .ok_or("--agent needs a valid agent ID")?
                        .to_owned(),
                );
            }
            "--apply" if apply.is_none() => {
                let digest = args
                    .next()
                    .ok_or("--apply needs the reviewed plan or digest")?;
                if !valid_digest(digest) {
                    return Err("--apply needs the exact 64-character plan or digest".into());
                }
                apply = Some(digest.to_owned());
            }
            flag if flag.starts_with('-') => {
                return Err(format!("invalid or repeated package option {flag:?}"));
            }
            _ => words.push(word),
        }
    }
    let target = match (project, shared, role) {
        (None, false, None) => Target::User,
        (None, true, None) => Target::SharedUser,
        (Some(dir), false, None) => Target::Project {
            project: absolute(dir)?,
        },
        (Some(dir), true, None) => Target::SharedProject {
            project: absolute(dir)?,
        },
        (None, false, Some(role)) => Target::Role { role },
        _ => return Err("--agent cannot be combined with --shared or --project".into()),
    };
    match words.as_slice() {
        ["list"] | ["list", _] if target == Target::User && apply.is_none() => {
            Ok(Command::Catalog {
                query: words.get(1).copied().unwrap_or_default().to_owned(),
                refresh,
            })
        }
        _ if refresh => Err("--refresh applies only to the signed catalog list".into()),
        ["install", id] if valid_id(id) => Ok(Command::Install {
            id: (*id).to_owned(),
            target,
            apply,
        }),
        ["skill", "list"] if apply.is_none() => Ok(Command::Skill(Skill::List { target })),
        ["skill", "install", directory] => {
            let source = absolute(Path::new(directory))?;
            Ok(Command::Skill(match apply {
                Some(expected_plan) => Skill::Install {
                    source,
                    target,
                    expected_plan,
                },
                None => Skill::Preview { source, target },
            }))
        }
        ["skill", "uninstall", name] if valid_id(name) => Ok(Command::Skill(Skill::Uninstall {
            name: (*name).into(),
            target,
            expected_digest: apply.ok_or("use --apply DIGEST from package skill list")?,
        })),
        ["bundle", "list"] if target == Target::User && apply.is_none() => {
            Ok(Command::Bundle(BundleRequest::List))
        }
        ["bundle", "forget", id] if target == Target::User && valid_id(id) => {
            Ok(Command::Bundle(BundleRequest::Forget {
                id: (*id).into(),
                expected_digest: apply.ok_or("use --apply DIGEST from package bundle list")?,
            }))
        }
        _ => Err(format!("invalid package command\n{USAGE}")),
    }
}

fn discover<'a>(catalog: &'a Catalog, query: &str) -> Vec<&'a Entry> {
    let query = query.to_lowercase();
    catalog
        .entries
        .iter()
        .filter(|entry| {
            [
                &entry.id,
                &entry.name,
                &entry.description,
                &entry.publisher,
                &format!("{:?}", entry.kind),
            ]
            .iter()
            .any(|field| field.to_lowercase().contains(&query))
        })
        .collect()
}

fn catalog_list(catalog: &Catalog, query: &str, json: bool) -> String {
    let entries = discover(catalog, query);
    if !json {
        let mut text = format!("{} · {} packages", catalog.source_label(), entries.len());
        for entry in entries {
            let _ = write!(
                text,
                "\n{:<24} {:<10} {:<10} {} · {}\n    {}",
                entry.id,
                format!("{:?}", entry.kind),
                entry.version,
                entry.name,
                entry.publisher,
                entry.description
            );
        }
        return text;
    }
    let packages: Vec<_> = entries.into_iter().map(|entry| json!({
            "id": entry.id, "kind": entry.kind, "name": entry.name, "version": entry.version,
            "publisher": entry.publisher, "description": entry.description, "provides": entry.provides,
            "dependencies": entry.dependencies, "required_agents": entry.required_agents,
            "exports": entry.exports, "permissions": entry.permissions, "digest": entry.digest,
        }))
        .collect();
    json!({"catalog": catalog.source_label(), "revision": catalog.version, "packages": packages})
        .to_string()
}

pub async fn run(
    command: Command,
    json: bool,
    send: impl AsyncFn(ControlRequest) -> Result<String, String>,
) -> Result<String, String> {
    run_with_store(command, json, send, Store::remote).await
}

async fn run_with_store(
    command: Command,
    json: bool,
    send: impl AsyncFn(ControlRequest) -> Result<String, String>,
    store: impl FnOnce() -> Result<Store, String>,
) -> Result<String, String> {
    let mut review = None;
    let output = match command {
        Command::Catalog { query, refresh } => {
            let catalog = store()?.load(refresh).await?;
            return Ok(catalog_list(&catalog, &query, json));
        }
        Command::Install { id, target, apply } => {
            let store = store()?;
            let catalog = store.load(false).await?;
            let plan =
                install::preview(&store, &catalog, &id, target, |request| send(request)).await?;
            if let Some(expected) = apply {
                install::apply(&store, &plan, &expected, |request| send(request)).await?;
                json!({"installed": id, "applied_plan": plan.expected_plan})
            } else {
                review = Some(
                    "Applying this plan installs dependencies and approves the listed native packages.",
                );
                json!(plan)
            }
        }
        Command::Skill(request) => {
            if matches!(request, Skill::Preview { .. }) {
                review =
                    Some("Review the skill instructions, destination and files before installing.");
            }
            decode(send(ControlRequest::ManageSkillPackage { request }).await?)?
        }
        Command::Bundle(request) => decode(send(ControlRequest::ManageBundle { request }).await?)?,
    };
    // Encode all untrusted text, including instructions, so terminal control
    // characters in a local skill can never redraw its own approval prompt.
    if json {
        Ok(output.to_string())
    } else {
        let mut text = serde_json::to_string_pretty(&output).map_err(|e| e.to_string())?;
        if let Some(message) = review {
            if output["modified"] == true {
                text.push_str(
                    "\nThis skill has local changes. Installation is blocked to preserve them.",
                );
            } else {
                let plan = output["expected_plan"]
                    .as_str()
                    .filter(|digest| valid_digest(digest))
                    .ok_or("invalid plan in package preview")?;
                let _ = write!(
                    text,
                    "\n{message}\nTo confirm, repeat the command with --apply {plan}"
                );
            }
        }
        Ok(text)
    }
}

fn valid_digest(digest: &str) -> bool {
    digest.len() == 64
        && digest
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn decode(text: String) -> Result<Value, String> {
    serde_json::from_str(&text).map_err(|error| format!("invalid server package reply: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn package(words: &[&str]) -> Result<Command, String> {
        parse(
            &words.iter().map(|word| (*word).into()).collect::<Vec<_>>(),
            None,
        )
    }

    #[test]
    fn catalog_installation_defaults_to_review_without_sharing_or_approval() {
        assert_eq!(
            package(&["install", "starter"]).unwrap(),
            Command::Install {
                id: "starter".into(),
                target: Target::User,
                apply: None,
            }
        );
        let plan = "d".repeat(64);
        assert_eq!(
            package(&["install", "starter", "--apply", &plan, "--shared"]).unwrap(),
            Command::Install {
                id: "starter".into(),
                target: Target::SharedUser,
                apply: Some(plan)
            },
        );
        assert_eq!(
            package(&["list", "search", "--refresh"]).unwrap(),
            Command::Catalog {
                query: "search".into(),
                refresh: true
            }
        );
    }

    #[test]
    fn cli_routes_package_commands_and_exposes_help() {
        let args = [
            "package",
            "skill",
            "list",
            "--project",
            ".",
            "--shared",
            "--json",
        ]
        .map(str::to_owned);
        let cli = crate::cli::parse(&args).unwrap();
        assert_eq!(
            cli.mode,
            crate::cli::Mode::Package(
                Command::Skill(Skill::List {
                    target: Target::SharedProject {
                        project: absolute(Path::new(".")).unwrap(),
                    }
                }),
                true
            )
        );
        let help = crate::cli::help_text(Some("package")).unwrap();
        assert!(help.contains("skill install DIRECTORY"));
        assert!(help.contains("bundle forget"));
    }

    #[test]
    fn package_commands_reject_ambiguous_scope_remote_and_missing_or_invalid_confirmation() {
        let digest = "a".repeat(64);
        for spec in [
            &[
                "skill", "install", "./source", "--agent", "writer", "--shared",
            ][..],
            &["install", "starter", "--apply", "not-a-plan"],
            &["install", "starter", "--apply", &digest, "--apply", &digest],
            &["list", "--apply", &digest],
            &["skill", "list", "--refresh"],
            &["skill", "uninstall", "starter"],
            &["bundle", "forget", "starter"],
            &["bundle", "list", "--shared"],
            &["install", "starter", "--remote", ":9810"],
            &["install", "starter", "--shared", "--shared"],
        ] {
            assert!(package(spec).is_err(), "{spec:?}");
        }
    }

    #[tokio::test]
    async fn skill_preview_uses_owner_ipc_and_never_emits_terminal_controls() {
        let command = package(&["skill", "install", "./review", "--agent", "writer"]).unwrap();
        let text = run(command, false, async |request| {
            let ControlRequest::ManageSkillPackage {
                request:
                    Skill::Preview {
                        source,
                        target: Target::Role { role },
                    },
            } = request
            else {
                panic!("only preview is allowed")
            };
            assert_eq!(source, absolute(Path::new("./review")).unwrap());
            assert_eq!(role, "writer");
            Ok(
                json!({"instructions": "\u{1b}[2Jerase", "expected_plan": "a".repeat(64)})
                    .to_string(),
            )
        })
        .await
        .unwrap();
        assert!(text.ends_with(&format!("--apply {}", "a".repeat(64))));
        assert!(!text.contains('\u{1b}'));
    }

    #[tokio::test]
    async fn owner_mutations_carry_the_exact_reviewed_scope_and_digest() {
        let digest = "5".repeat(64);
        let shared = Target::SharedUser;
        let install = package(&["skill", "install", ".", "--shared", "--apply", &digest]).unwrap();
        let response = run(install, true, async |request| {
            assert!(matches!(request, ControlRequest::ManageSkillPackage {
                request: Skill::Install { target, expected_plan, .. }
            } if target == shared && expected_plan == digest));
            Ok(r#"{"name":"review"}"#.into())
        })
        .await
        .unwrap();
        assert_eq!(response, r#"{"name":"review"}"#);
        let uninstall = package(&[
            "skill",
            "uninstall",
            "review",
            "--shared",
            "--apply",
            &digest,
        ])
        .unwrap();
        assert_eq!(
            uninstall,
            Command::Skill(Skill::Uninstall {
                name: "review".into(),
                target: shared,
                expected_digest: digest.clone()
            })
        );
        let forget = package(&["bundle", "forget", "starter", "--apply", &digest]).unwrap();
        let result = run(forget, true, async |request| {
            assert!(matches!(request, ControlRequest::ManageBundle {
                request: BundleRequest::Forget {id, expected_digest}
            } if id == "starter" && expected_digest == digest));
            Err("changed".into())
        })
        .await;
        assert_eq!(result.unwrap_err(), "changed");
    }

    #[test]
    fn discovery_matches_name_kind_and_publisher_without_network_access() {
        let catalog: Catalog = serde_json::from_value(json!({
            "version": 7, "target": "any", "expires": 0, "schema": 3, "entries": [{
                "id": "review", "kind": "skill", "name": "Code Review",
                "version": "1.0.0", "description": "Checks changes", "publisher": "QA team",
                "endpoint": "", "static_key": false, "permissions": [], "dependencies": [],
                "digest": "a".repeat(64), "files": []
            }]
        }))
        .unwrap();
        for query in ["CODE", "skill", "qa Team", "changes"] {
            assert_eq!(discover(&catalog, query)[0].id, "review");
        }
        assert!(discover(&catalog, "missing").is_empty());
        assert!(catalog_list(&catalog, "qa", false).contains("Code Review"));
        assert_eq!(
            decode(catalog_list(&catalog, "qa", true)).unwrap()["packages"][0]["kind"],
            "skill"
        );
    }
}

#[cfg(test)]
mod smoke;

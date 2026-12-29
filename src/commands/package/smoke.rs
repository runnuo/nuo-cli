//! Optional owner IPC integration test. The production CLI always uses the
//! signed remote store. This test injects a pinned local catalog fixture.
use super::*;
use std::{env, path::PathBuf};

async fn invoke(words: &[&str]) -> Result<Value, String> {
    let args = ["package", "--json"]
        .into_iter()
        .chain(words.iter().copied())
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let crate::cli::Mode::Package(command, json) = crate::cli::parse(&args)?.mode else {
        panic!("expected a package command")
    };
    let result = run_with_store(command, json, nuo::transport::owner_extension, || {
        let dirs = nuo_host::paths::get();
        let bundle = PathBuf::from(env::var_os("NUO_TEST_PACKAGE_CATALOG").unwrap());
        let pin = env::var("NUO_TEST_PACKAGE_PIN").unwrap();
        Store::new(&dirs.state_dir, dirs.cache_dir, Some((bundle, pin)), false)
    })
    .await?;
    decode(result)
}

async fn install(id: &str) -> Value {
    let preview = invoke(&["install", id]).await.unwrap();
    let token = preview["expected_plan"].as_str().unwrap();
    let applied = invoke(&["install", id, "--apply", token]).await.unwrap();
    assert_eq!(applied["installed"], id);
    assert_eq!(applied["applied_plan"], token);
    preview
}

#[tokio::test]
#[ignore = "requires check_wire.py with a private daemon and pinned local catalog"]
async fn package_owner_round_trip() {
    let home = PathBuf::from(env::var_os("NUO_HOME").unwrap());
    let discovery = PathBuf::from(env::var_os("NUO_TEST_DISCOVERY").unwrap());
    assert!(home.is_absolute() && discovery.starts_with(&home));
    assert_eq!(discovery, nuo_host::discovery::global_discovery_path());

    let skill = "release-review";
    let suite = "scout-suite";
    let catalog = invoke(&["list", skill]).await.unwrap();
    assert_eq!(catalog["packages"][0]["id"], skill);
    assert_eq!(invoke(&["skill", "list"]).await.unwrap(), json!([]));
    let first = install(skill).await;
    let details = &first["items"][0]["skill"];
    assert!(!details["instructions"].as_str().unwrap().is_empty());
    let path = Path::new(details["path"].as_str().unwrap());
    assert!(path.starts_with(&home) && path.join("SKILL.md").is_file());
    let stale = first["expected_plan"].as_str().unwrap();
    assert!(invoke(&["install", skill, "--apply", stale]).await.is_err());
    assert_eq!(install(skill).await["items"][0]["change"], "keep");

    assert_eq!(invoke(&["bundle", "list"]).await.unwrap(), json!([]));
    let plan = install(suite).await;
    let items = plan["items"].as_array().unwrap();
    assert_eq!(items.last().unwrap()["id"], suite);
    let receipts = invoke(&["bundle", "list"]).await.unwrap();
    let receipt = &receipts[0];
    assert_eq!(receipt["id"], suite);
    let members = receipt["members"].as_object().unwrap();
    assert!(members.contains_key("web"));
    assert_eq!(members.len(), items.len() - 1);
    for item in &items[..items.len() - 1] {
        assert_eq!(members[item["id"].as_str().unwrap()], item["digest"]);
    }
    let repeat = install(suite).await;
    assert!(
        repeat["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["change"] == "keep")
    );
    assert_eq!(invoke(&["bundle", "list"]).await.unwrap(), receipts);
    invoke(&[
        "bundle",
        "forget",
        suite,
        "--apply",
        receipt["digest"].as_str().unwrap(),
    ])
    .await
    .unwrap();
    assert_eq!(invoke(&["bundle", "list"]).await.unwrap(), json!([]));
    let after = invoke(&["install", suite]).await.unwrap();
    assert!(
        after["items"].as_array().unwrap()[..items.len() - 1]
            .iter()
            .all(|item| item["change"] == "keep")
    );

    let installed = invoke(&["skill", "list"]).await.unwrap();
    assert_eq!(installed[0]["name"], skill);
    invoke(&[
        "skill",
        "uninstall",
        skill,
        "--apply",
        installed[0]["digest"].as_str().unwrap(),
    ])
    .await
    .unwrap();
    assert!(!path.exists());
    assert_eq!(invoke(&["skill", "list"]).await.unwrap(), json!([]));

    // A local folder is reviewed and installed through the same owner.
    let source = home.join("local-sample");
    std::fs::create_dir(&source).unwrap();
    let document = source.join("SKILL.md");
    let body =
        "---\nname: local-sample\ndescription: Review a local sample\n---\nCheck the sample.\n";
    std::fs::write(&document, body).unwrap();
    let directory = source.to_str().unwrap();
    let project = home.to_str().unwrap();
    let args = [
        "skill",
        "install",
        directory,
        "--project",
        project,
        "--shared",
    ];
    let preview = invoke(&args).await.unwrap();
    let dest = home.join(".agents/skills/local-sample/SKILL.md");
    assert!(!dest.exists());
    let confirm = [
        &args[..],
        &["--apply", preview["expected_plan"].as_str().unwrap()],
    ]
    .concat();
    std::fs::write(&document, format!("{body}Changed after review.")).unwrap();
    assert!(invoke(&confirm).await.is_err());
    assert!(!dest.exists());
    std::fs::write(&document, body).unwrap();
    invoke(&confirm).await.unwrap();
    assert_eq!(std::fs::read_to_string(&dest).unwrap(), body);
    let remove = [
        "skill",
        "uninstall",
        "local-sample",
        "--project",
        project,
        "--shared",
        "--apply",
        preview["digest"].as_str().unwrap(),
    ];
    std::fs::write(&dest, "Edited locally.").unwrap();
    assert!(invoke(&remove).await.is_err());
    assert_eq!(std::fs::read_to_string(&dest).unwrap(), "Edited locally.");
    std::fs::write(&dest, body).unwrap();
    invoke(&remove).await.unwrap();
    assert!(!dest.exists());
}

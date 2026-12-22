#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#[cfg(unix)]
mod uninstall;
#[cfg(unix)]
mod wire_fixture;

#[test]
fn version_works_with_an_empty_home_and_no_daemon() {
    let home = tempfile::tempdir().unwrap();
    let result = std::process::Command::new(env!("CARGO_BIN_EXE_nuo"))
        .env_clear()
        .env("HOME", home.path())
        .env("NUO_HOME", home.path())
        .arg("--version")
        .output()
        .unwrap();
    assert!(result.status.success());
    let output = String::from_utf8(result.stdout).unwrap();
    assert_eq!(
        output.split_whitespace().nth(1),
        Some(env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn init_completes_partial_projects_and_preserves_user_files() {
    let home = tempfile::tempdir().unwrap();
    let project = home.path().join("project");
    std::fs::create_dir_all(project.join(".nuo/skills")).unwrap();
    std::fs::write(project.join("AGENTS.md"), "existing").unwrap();
    std::fs::write(project.join(".gitignore"), "local").unwrap();
    for repeat in [false, true] {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_nuo"))
            .env_clear()
            .env("HOME", home.path())
            .env("NUO_HOME", home.path())
            .arg("init")
            .arg(&project)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        assert_eq!(
            String::from_utf8_lossy(&out.stdout).contains("Nothing to do"),
            repeat
        );
        assert!(project.join(".nuo/instructions/.keep").is_file());
        assert!(project.join(".nuo/skills/example/SKILL.md").is_file());
        assert!(!project.join(".agents").exists());
        assert_eq!(
            std::fs::read_to_string(project.join("AGENTS.md")).unwrap(),
            "existing"
        );
        assert_eq!(
            std::fs::read_to_string(project.join(".gitignore")).unwrap(),
            "local"
        );
    }
}

#[cfg(unix)]
#[test]
fn init_rejects_redirected_skill_directories() {
    let home = tempfile::tempdir().unwrap();
    let project = home.path().join("project");
    let outside = home.path().join("outside");
    std::fs::create_dir_all(project.join(".nuo")).unwrap();
    std::fs::create_dir(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, project.join(".nuo/skills")).unwrap();
    let result = std::process::Command::new(env!("CARGO_BIN_EXE_nuo"))
        .env_clear()
        .env("HOME", home.path())
        .env("NUO_HOME", home.path())
        .arg("init")
        .arg(&project)
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert_eq!(std::fs::read_dir(outside).unwrap().count(), 0);
}

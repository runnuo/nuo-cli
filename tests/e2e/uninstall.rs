use std::process::Command;

#[test]
fn uninstall_removes_only_the_client_and_can_be_repeated() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let home = temp.path();
    let prefix = home.join("custom prefix");
    let bin = prefix.join("bin");
    std::fs::create_dir_all(&bin)?;
    let cli = bin.join("nuo");
    let server = bin.join("nuo-server");
    std::fs::write(&cli, "client")?;
    std::fs::write(&server, "server")?;
    let mut uninstall = Command::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/scripts/dev/uninstall.sh"
    ));
    uninstall.env("HOME", home).env("PREFIX", prefix);
    assert!(!uninstall.env("NUO_HOME", home).output()?.status.success());
    assert!(cli.exists());
    uninstall.env_remove("NUO_HOME");
    for _ in 0..2 {
        assert!(uninstall.output()?.status.success());
        assert!(!cli.exists());
        assert_eq!(std::fs::read_to_string(&server)?, "server");
    }
    std::os::unix::fs::symlink(&server, &cli)?;
    assert!(!uninstall.output()?.status.success());
    assert!(cli.is_symlink());
    Ok(())
}

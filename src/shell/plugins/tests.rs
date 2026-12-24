use super::*;
use crate::shell::input::{Dispatch, InputAction, registered_global_action};
use crate::shell::keymap::{parse_key, resolve_global_key_with};
use graticule::{CharsetStandard, TerminalProfile};
use serde_json::json;
use tempfile::tempdir;

const CONSOLE: &str = include_str!("../../../examples/plugins/console.json");

fn load(dir: &Path, global: &mut GlobalOverrides) -> (Plugins, TerminalProfile) {
    let mut profile = TerminalProfile::direct_color();
    let plugins = Plugins::load(dir, &mut profile, global, &SurfaceOverrides::default());
    (plugins, profile)
}

#[test]
fn example_selects_native_ascii_and_adds_shortcuts_only_for_this_launch() {
    let tmp = tempdir().unwrap();
    let path = tmp.path().join("console.json");
    fs::write(&path, CONSOLE).unwrap();
    let mut dispatch = Dispatch::default();
    let (plugins, profile) = load(tmp.path(), &mut dispatch.key_overrides);
    assert_eq!(plugins.ids, ["console"]);
    assert!(plugins.warnings.is_empty());
    assert_eq!(plugins.wordmark.unwrap().len(), 4);
    let theme = crate::shell::Theme::resolve_with_profile("", &Default::default(), &[], &profile);
    assert_eq!(theme.glyphs.border_v, "|");
    assert_eq!(
        profile.color_standard,
        TerminalProfile::direct_color().color_standard
    );
    for key in ["f6", "alt+,"] {
        assert!(matches!(
            registered_global_action(parse_key(key).unwrap(), &dispatch),
            Some(InputAction::NavigateSettings)
        ));
    }
    assert!(matches!(
        registered_global_action(parse_key("f7").unwrap(), &dispatch),
        Some(InputAction::OpenNotices)
    ));

    fs::remove_file(path).unwrap();
    let mut fresh = GlobalOverrides::default();
    let (plugins, profile) = load(tmp.path(), &mut fresh);
    assert!(fresh.is_empty() && plugins.ids.is_empty());
    assert_eq!(profile.charset_standard, CharsetStandard::Utf8);
}

#[test]
fn first_package_wins_and_later_package_is_rejected_atomically() {
    let tmp = tempdir().unwrap();
    fs::write(tmp.path().join("console.json"), CONSOLE).unwrap();
    fs::write(
        tmp.path().join("a.json"),
        r#"{
        "schema_version":1,"host":"cli","id":"a",
        "behavior":{"shortcuts":[{"key":"f7","action":"palette"}]}
    }"#,
    )
    .unwrap();
    let mut global = GlobalOverrides::default();
    let (plugins, profile) = load(tmp.path(), &mut global);
    assert_eq!(plugins.ids, ["a"]);
    assert_eq!(plugins.warnings.len(), 1);
    assert_eq!(profile.charset_standard, CharsetStandard::Utf8);
    assert_eq!(
        resolve_global_key_with(parse_key("f6").unwrap(), &global),
        None
    );
    assert_eq!(
        resolve_global_key_with(parse_key("f7").unwrap(), &global),
        Some(CommandId::CommandPalette)
    );
}

#[test]
fn package_never_takes_a_user_shortcut() {
    let tmp = tempdir().unwrap();
    fs::write(tmp.path().join("console.json"), CONSOLE).unwrap();
    let map = std::collections::HashMap::from([("settings".to_string(), "f7".to_string())]);
    let mut global = GlobalOverrides::from_config(&map);
    assert!(load(tmp.path(), &mut global).0.ids.is_empty());
    assert_eq!(
        resolve_global_key_with(parse_key("f7").unwrap(), &global),
        Some(CommandId::NavigateSettings)
    );
    let surface = SurfaceOverrides::from_config(&std::collections::HashMap::from([(
        "open_history".to_string(),
        "f6".to_string(),
    )]));
    let mut global = GlobalOverrides::default();
    let plugins = Plugins::load(
        tmp.path(),
        &mut TerminalProfile::direct_color(),
        &mut global,
        &surface,
    );
    assert!(plugins.ids.is_empty() && global.is_empty());
}

#[test]
fn reject_wrong_host_unsupported_fields_and_invalid_bindings() {
    let tmp = tempdir().unwrap();
    let path = tmp.path().join("console.json");
    for (field, value) in [
        ("host", json!("desktop")),
        ("host", json!("server")),
        ("schema_version", json!(2)),
        ("id", json!("different")),
        ("command", json!("foo")),
        ("renderers", json!({"glyphs":"script"})),
        ("renderers", json!({"glyphs":null})),
        ("renderers", json!({"wordmark":"\u{1b}[2J"})),
        ("renderers", json!({"wordmark":"    "})),
        (
            "behavior",
            json!({"shortcuts":[{"key":"esc","action":"palette"}]}),
        ),
        (
            "behavior",
            json!({"shortcuts":[{"key":"f8","action":"execute_command"}]}),
        ),
        (
            "behavior",
            json!({"shortcuts":[{"key":"f8","action":"palette"},{"key":"f8","action":"settings"}]}),
        ),
    ] {
        let mut manifest: serde_json::Value = serde_json::from_str(CONSOLE).unwrap();
        manifest[field] = value;
        fs::write(&path, manifest.to_string()).unwrap();
        let mut global = GlobalOverrides::default();
        let (plugins, profile) = load(tmp.path(), &mut global);
        assert!(plugins.ids.is_empty() && global.is_empty(), "{manifest}");
        assert_eq!(plugins.warnings.len(), 1);
        assert_eq!(profile.charset_standard, CharsetStandard::Utf8);
    }
}

#[test]
fn missing_and_disabled_are_quiet_and_bad_files_do_not_hide_valid_packages() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path();
    let mut global = GlobalOverrides::default();
    assert!(
        load(&dir.join("missing"), &mut global)
            .0
            .warnings
            .is_empty()
    );
    fs::write(
        dir.join("disabled.json"),
        r#"{"schema_version":1,"host":"cli","id":"disabled","enabled":false,"renderers":{"glyphs":"ascii"}}"#,
    )
    .unwrap();
    fs::write(
        dir.join("paused.json"),
        r#"{"schema_version":1,"host":"cli","id":"paused","enabled":false}"#,
    )
    .unwrap();
    fs::write(dir.join("console.json"), CONSOLE).unwrap();
    fs::write(dir.join("broken.json"), "{").unwrap();
    fs::write(dir.join("big.json"), vec![b' '; MAX_BYTES as usize + 1]).unwrap();
    fs::create_dir(dir.join("folder.json")).unwrap();
    let (plugins, _) = load(dir, &mut global);
    assert_eq!(plugins.ids, ["console"]);
    assert_eq!(plugins.warnings.len(), 3);
}

#[test]
fn relative_locations_and_empty_enabled_packages_are_rejected() {
    let mut global = GlobalOverrides::default();
    assert_eq!(load(Path::new("plugins"), &mut global).0.warnings.len(), 1);
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join("empty.json"),
        r#"{"schema_version":1,"host":"cli","id":"empty"}"#,
    )
    .unwrap();
    let (plugins, _) = load(dir.path(), &mut global);
    assert!(plugins.ids.is_empty());
    assert_eq!(plugins.warnings.len(), 1);
}

#[cfg(unix)]
#[test]
fn shared_writable_package_never_claims_a_renderer_or_shortcut() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempdir().unwrap();
    let path = dir.path().join("console.json");
    fs::write(&path, CONSOLE).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o660)).unwrap();
    let mut global = GlobalOverrides::default();
    let (plugins, profile) = load(dir.path(), &mut global);
    assert!(plugins.ids.is_empty() && plugins.wordmark.is_none() && global.is_empty());
    assert_eq!(plugins.warnings.len(), 1);
    assert_eq!(profile.charset_standard, CharsetStandard::Utf8);
}

#[cfg(unix)]
#[test]
fn symlinked_files_and_plugin_directory_are_ignored() {
    use std::os::unix::fs::symlink;
    let tmp = tempdir().unwrap();
    let dir = tmp.path();
    fs::write(dir.join("other"), CONSOLE).unwrap();
    symlink(dir.join("other"), dir.join("console.json")).unwrap();
    symlink(dir, dir.join("alias")).unwrap();
    for path in [dir, &dir.join("alias")] {
        let (plugins, _) = load(path, &mut GlobalOverrides::default());
        assert!(plugins.ids.is_empty());
        assert_eq!(plugins.warnings.len(), 1);
    }
}

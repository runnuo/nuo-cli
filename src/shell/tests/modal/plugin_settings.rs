//! Settings → plugin configuration pages.
//!
//! These tests pin the *client half* of the generic plugin surface: that a
//! settings page is generated from the schema the server publishes (so a newly
//! declared plugin or option appears without any shell edit), that the rows the
//! page offers are the fields that currently apply, and that each row turns
//! into the one revisioned `AgentRequest` the server's handler expects. The
//! server half (validating against the schema, persisting, hot-swapping) is
//! covered by `nuo-server`'s `handlers_plugin_config` tests.

use super::*;
use crate::shell::client::ClientOutbound;

/// A settings app holding the `demo` plugin snapshot at `revision`.
fn settings_app(view: nuo_protocol::PluginConfigView) -> App {
    let mut app = crate::shell::tests::new_app_for_relay_tests();
    app.switch_scene(crate::shell::surfaces::SceneKind::Settings);
    app.surfaces.plugin_configs = vec![view];
    app
}

/// Select the settings page whose slug is `slug`, with its detail cursor on
/// `row`.
fn open_page(app: &mut App, slug: &str, row: usize) {
    let pages = app.settings_pages();
    let index = nuo_view::views::settings::resolve_category(slug, &pages)
        .unwrap_or_else(|| panic!("settings page `{slug}` exists in {pages:?}"));
    app.surfaces.config_category = index;
    app.surfaces.config_focus = crate::shell::overlays::ConfigFocus::Detail;
    app.surfaces.config_detail_index = row;
}

/// Drain the outbound channel and return the one `AgentRequest` it carries.
fn single_request(rx: &mut mpsc::Receiver<ClientOutbound>) -> AgentRequest {
    let outbound = rx.try_recv().expect("one intent must be sent");
    let ClientOutbound::Request { request, .. } = outbound else {
        panic!("expected a Request frame, got {outbound:?}");
    };
    assert!(
        rx.try_recv().is_err(),
        "a settings edit must emit exactly one intent"
    );
    request
}

fn update_of(request: AgentRequest) -> nuo_protocol::PluginConfigUpdate {
    let AgentRequest::UpdatePluginConfig(update) = request else {
        panic!("expected UpdatePluginConfig, got {request:?}");
    };
    *update
}

async fn submit_editor(app: &mut App) {
    let runtime = crate::shell::event_loop::UiRuntime::minimal_for_test();
    let action = crate::shell::input::InputAction::SubmitModelEditor;
    crate::shell::event_loop::actions::dispatch_action_for_test(app, &runtime, action, "s1").await;
}

/// Every group the plugin declares is its own page, and the nav's pages come
/// from the snapshot rather than from a hardcoded list.
#[test]
fn each_declared_group_is_a_page_and_pages_are_derived_from_the_snapshot() {
    let app = settings_app(plugin_config_fixture(0));
    let pages = app.settings_pages();
    let slugs: Vec<&str> = pages.iter().map(|page| page.slug.as_str()).collect();
    assert_eq!(
        slugs,
        [
            "appearance",
            "components",
            "demo/search",
            "demo/reader",
            "system"
        ],
        "client-owned pages, one page per declared group in schema order, then system"
    );
    assert_eq!(pages[2].title, "Demo Search");
    assert_eq!(pages[3].title, "Demo Reader");

    // Without the snapshot only the built-in pages exist.
    let mut bare = crate::shell::tests::new_app_for_relay_tests();
    bare.surfaces.plugin_configs.clear();
    let slugs: Vec<String> = bare
        .settings_pages()
        .into_iter()
        .map(|page| page.slug)
        .collect();
    assert_eq!(slugs, ["appearance", "components", "system"]);
}

/// The enum row opens a dropdown built from the field's declared options, and
/// the context names the plugin and the field so the confirmation handler can
/// address the exact setting.
#[test]
fn the_enum_row_lists_the_declared_options() {
    let mut app = settings_app(plugin_config_fixture(3));
    open_page(&mut app, "demo/search", 0);
    crate::shell::event_loop::actions::handle_config_activate(&mut app);

    let (dropdown, _anchor) = app
        .surfaces
        .config_dropdown
        .as_ref()
        .expect("activating the enum row opens its dropdown");
    assert_eq!(
        dropdown.context.as_deref(),
        Some("plugin_config:demo:search.provider"),
        "the confirmation handler keys on this context"
    );
    let ids: Vec<&str> = dropdown.items.iter().map(|item| item.id.as_str()).collect();
    assert_eq!(ids, ["keyless", "hosted", "disabled"]);
}

/// Confirming an option sends the value channel for that one field, carrying
/// the revision the client rendered. Driven through the real key dispatch —
/// the dropdown is a mounted modal component, so ↓ then Enter reaches the same
/// confirmation the pointer path does.
#[tokio::test]
async fn choosing_an_option_sends_a_revisioned_value_update() {
    use graticule::event::{Event, KeyCode, KeyEvent, KeyModifiers};

    let (tx, mut rx) = mpsc::channel(256);
    let mut app = settings_app(plugin_config_fixture(7));
    app.link.tx = tx;
    open_page(&mut app, "demo/search", 0);

    let mut terminal = graticule::TestTerminal::new(80, 24);
    let paint = |app: &mut App, terminal: &mut graticule::TestTerminal| {
        terminal.draw(|f| crate::shell::event_loop::render_frame(app, f, "s1"));
        app.viewport.ui.commit();
    };
    paint(&mut app, &mut terminal);
    crate::shell::event_loop::actions::handle_config_activate(&mut app);
    assert!(app.surfaces.config_dropdown.is_some());

    for code in [KeyCode::Down, KeyCode::Enter] {
        paint(&mut app, &mut terminal);
        let event = Event::Key(KeyEvent::new(code, KeyModifiers::NONE));
        crate::shell::event_loop::process_event_for_test(&mut app, &event, "s1").await;
    }
    assert!(
        app.surfaces.config_dropdown.is_none(),
        "confirming an option closes the dropdown"
    );

    let update = update_of(single_request(&mut rx));
    assert_eq!(update.plugin_id, "demo");
    assert_eq!(update.expected_revision, 7, "compare-and-swap revision");
    assert_eq!(
        update.values["search.provider"], "hosted",
        "↓ moves from `keyless` to the next declared option"
    );
    assert!(update.secrets.is_empty());
}

/// A secret field is edited blank — the stored value never crosses the wire —
/// and submitting sends the secret channel, never the value channel.
#[tokio::test]
async fn submitting_the_secret_editor_uses_the_secret_channel() {
    let (tx, mut rx) = mpsc::channel(256);
    let mut app = settings_app(plugin_config_fixture(2));
    // Select the credentialed backend so its token row becomes visible.
    app.surfaces.plugin_configs[0]
        .values
        .insert("search.provider".into(), serde_json::json!("hosted"));
    app.link.tx = tx;
    open_page(&mut app, "demo/search", 1);

    crate::shell::event_loop::actions::handle_config_activate(&mut app);
    assert_eq!(
        app.provider_editor.editor_target.as_deref(),
        Some("plugin_config:demo:search.hosted.token"),
        "the editor target names the plugin and the exact field"
    );
    assert!(
        app.composer.input.is_empty(),
        "a stored secret is never echoed back into the editor"
    );

    app.composer.input = "  s-1  ".to_string();
    submit_editor(&mut app).await;

    let update = update_of(single_request(&mut rx));
    assert_eq!(update.expected_revision, 2);
    assert!(
        update.values.is_empty(),
        "a secret stays off the value channel"
    );
    let secret = &update.secrets[0];
    assert_eq!(secret.field, "search.hosted.token");
    assert_eq!(secret.value, "s-1", "the value is trimmed");
    assert!(app.composer.input.is_empty(), "the composer is released");
    assert_eq!(app.provider_editor.editor_target, None);
}

/// A text field opens on its current value; submitting writes the value
/// channel, and clearing the text clears the stored override.
#[tokio::test]
async fn submitting_the_text_editor_writes_then_clears_the_value() {
    let (tx, mut rx) = mpsc::channel(256);
    let mut app = settings_app(plugin_config_fixture(4));
    app.surfaces.plugin_configs[0]
        .values
        .insert("search.provider".into(), serde_json::json!("hosted"));
    app.surfaces.plugin_configs[0].values.insert(
        "search.endpoint".into(),
        serde_json::json!("http://old/search"),
    );
    app.link.tx = tx;
    // `search.endpoint` is the third visible field once `hosted` is selected.
    open_page(&mut app, "demo/search", 2);

    crate::shell::event_loop::actions::handle_config_activate(&mut app);
    assert_eq!(app.composer.input, "http://old/search");

    app.composer.input = " http://new/search ".to_string();
    submit_editor(&mut app).await;
    let update = update_of(single_request(&mut rx));
    assert_eq!(update.expected_revision, 4);
    assert_eq!(update.values["search.endpoint"], "http://new/search");
    assert!(update.secrets.is_empty());

    // An empty submit clears the stored override.
    app.surfaces
        .surfaces
        .present_sheet(crate::shell::surfaces::SheetKind::ModelEditor);
    app.provider_editor.editor_target = Some("plugin_config:demo:search.endpoint".to_string());
    app.composer.input = "   ".to_string();
    submit_editor(&mut app).await;
    let update = update_of(single_request(&mut rx));
    assert!(
        update.values["search.endpoint"].is_null(),
        "an empty text value clears the stored override"
    );
}

/// The number row steps by the field's declared step and wraps at the declared
/// ceiling instead of emitting an out-of-range value.
#[test]
fn the_number_row_steps_and_wraps_within_the_declared_bounds() {
    let (tx, mut rx) = mpsc::channel(256);
    let mut app = settings_app(plugin_config_fixture(5));
    app.link.tx = tx;
    open_page(&mut app, "demo/search", 1);

    crate::shell::event_loop::actions::handle_config_activate(&mut app);
    let update = update_of(single_request(&mut rx));
    assert_eq!(update.values["timeout_secs"], 25, "20s steps to 25s");
    assert_eq!(update.expected_revision, 5);

    // At the ceiling the step wraps rather than growing without bound.
    app.surfaces.plugin_configs[0]
        .values
        .insert("timeout_secs".into(), serde_json::json!(120));
    crate::shell::event_loop::actions::handle_config_activate(&mut app);
    let update = update_of(single_request(&mut rx));
    assert_eq!(update.values["timeout_secs"], 1);
}

/// A boolean row toggles its own field.
#[test]
fn the_bool_row_toggles_its_value() {
    let (tx, mut rx) = mpsc::channel(256);
    let mut app = settings_app(plugin_config_fixture(1));
    app.link.tx = tx;
    open_page(&mut app, "demo/reader", 0);

    crate::shell::event_loop::actions::handle_config_activate(&mut app);
    let update = update_of(single_request(&mut rx));
    assert_eq!(update.values["reader.enabled"], true);
    assert_eq!(update.expected_revision, 1);
}

/// The cursor walks the *visible* fields only: a conditional field that does
/// not apply cannot be addressed, so the row under the cursor and the field it
/// activates always agree.
#[test]
fn the_cursor_walks_only_the_fields_that_apply() {
    let mut app = settings_app(plugin_config_fixture(0));
    open_page(&mut app, "demo/search", 0);
    let pages = app.settings_pages();
    let page = pages[app.surfaces.config_category].clone();
    let count = |app: &App| {
        nuo_view::views::settings::detail_item_count(
            &page,
            &app.surfaces.theme_files,
            &app.surfaces.plugin_configs,
            &app.surfaces.profile,
        )
    };
    assert_eq!(
        count(&app),
        2,
        "provider and timeout; the hosted fields are hidden"
    );

    app.surfaces.plugin_configs[0]
        .values
        .insert("search.provider".into(), serde_json::json!("hosted"));
    assert_eq!(count(&app), 4, "the token and endpoint rows appear");
}

/// Entering the settings scene asks the server for the authoritative snapshot:
/// the client never invents a plugin list, a schema, a revision, or a
/// readiness verdict.
#[test]
fn entering_the_settings_scene_queries_the_authoritative_snapshot() {
    let (tx, mut rx) = mpsc::channel(256);
    let mut app = crate::shell::tests::new_app_for_relay_tests();
    app.link.tx = tx;

    crate::shell::event_loop::actions::enter_scene(
        &mut app,
        crate::shell::surfaces::SceneKind::Settings,
        &crate::shell::event_loop::UiRuntime::minimal_for_test(),
    );

    let request = single_request(&mut rx);
    assert!(
        matches!(request, AgentRequest::QueryPluginConfig),
        "the settings scene opens on a query, not on a guessed snapshot: {request:?}"
    );
}

/// A `nuo settings <name>` startup request waits for the snapshot: the page
/// list's order and length depend on which plugins the server reports, so the
/// name cannot be resolved against an empty list. Applying the snapshot
/// resolves it and lands the cursor on the named page.
#[test]
fn a_pending_startup_page_resolves_once_the_snapshot_arrives() {
    let mut app = crate::shell::tests::new_app_for_relay_tests();
    app.surfaces.pending_settings_category = Some("demo/search".to_string());
    app.surfaces.config_category = 0;

    crate::shell::event_loop::apply::apply(
        &mut app,
        crate::shell::event_loop::mutations::AppMutation::PluginConfig(vec![
            plugin_config_fixture(0),
        ]),
    );

    assert_eq!(app.surfaces.pending_settings_category, None);
    assert_eq!(
        app.active_settings_page().map(|page| page.slug),
        Some("demo/search".to_string())
    );

    // An unknown page name is reported and leaves the cursor on the first page.
    app.surfaces.pending_settings_category = Some("no-such-page".to_string());
    app.surfaces.config_category = 0;
    crate::shell::event_loop::apply::apply(
        &mut app,
        crate::shell::event_loop::mutations::AppMutation::PluginConfig(vec![
            plugin_config_fixture(1),
        ]),
    );
    assert_eq!(app.surfaces.pending_settings_category, None);
    assert_eq!(app.surfaces.config_category, 0);
}

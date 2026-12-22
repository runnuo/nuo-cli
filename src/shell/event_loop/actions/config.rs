//! Configuration, presets and settings handlers.
use crate::shell::App;
use crate::shell::event_loop::actions::navigation::enter_panel;
use crate::shell::event_loop::runtime::UiRuntime;
use crate::shell::event_loop::sync::show_local_toast;
use crate::shell::surfaces::{SceneKind, SheetKind};
use nuo_protocol::AgentRequest;

pub(crate) fn select_connection_preset(
    app: &mut App,
    forced_method: Option<nuo_protocol::LoginMethod>,
) {
    if !app
        .surfaces
        .surfaces
        .contains_sheet(SheetKind::ProviderPreset)
    {
        return;
    }
    let Some(preset) = app
        .surfaces
        .connection_templates
        .get(app.provider_editor.preset_choice)
        .cloned()
    else {
        return;
    };
    if !preset.oauth_first() {
        if forced_method.is_some() {
            show_local_toast(
                app,
                "This connection signs in with an API key; there is no OAuth method to choose.",
                true,
                std::time::Duration::from_millis(2600),
            );
        } else {
            app.open_custom_provider_editor(&preset);
        }
        return;
    }

    let method = forced_method
        .or(preset.default_login_method)
        .or_else(|| preset.auth.default_login_method());
    let Some(method) = method else {
        show_local_toast(
            app,
            "This connection has no available OAuth login method.",
            true,
            std::time::Duration::from_millis(2600),
        );
        return;
    };
    let supports_method = preset.default_login_method.map_or_else(
        || preset.auth.supports_login_method(method),
        |default| default == method,
    );
    if !supports_method {
        show_local_toast(
            app,
            match method {
                nuo_protocol::LoginMethod::Browser => {
                    "Browser PKCE login is not supported by this connection."
                }
                nuo_protocol::LoginMethod::Device => {
                    "Device login is not supported by this connection."
                }
            },
            true,
            std::time::Duration::from_millis(2600),
        );
        return;
    }

    app.begin_oauth_add(&preset, method);
    app.send_intent(AgentRequest::AuthorizeOAuth {
        method,
        auth: preset.auth.clone(),
    });
}

/// Inspect the active thread's connection (ModelBar, palette): a scene-layer
/// reading of the chat scene, not the App-scoped management list, so the tab
/// strip stays live while it is up.
pub(crate) fn open_active_connection_detail(
    app: &mut App,
    runtime: &UiRuntime,
    viewed_session_id: &str,
) {
    let target_id = if !app.threads.current_provider.is_empty() {
        app.threads.current_provider.clone()
    } else {
        app.providers_filtered()
            .first()
            .map(|p| p.id.clone())
            .unwrap_or_default()
    };
    // With nothing to inspect the dialog could only spin; say why instead.
    if target_id.is_empty() {
        show_local_toast(
            app,
            "No connection to inspect yet: add one from Connections.",
            false,
            std::time::Duration::from_millis(2400),
        );
        return;
    }
    // `enter_panel` returns whether this was the first open, not whether the
    // dialog is now active; check the router directly so reopens still seed
    // the dialog and trigger background revalidation.
    enter_panel(
        app,
        crate::shell::surfaces::DialogKind::ConnectionDetail,
        runtime,
        viewed_session_id,
    );
    if app.active_dialog() != Some(crate::shell::surfaces::DialogKind::ConnectionDetail) {
        return;
    }
    // Seed from the client SWR cache if available so reopening renders
    // immediately while the fresh server query runs in the background.
    let cached = app.telemetry.connection_details.get(&target_id).cloned();
    let dlg = app
        .surfaces
        .surfaces
        .dlg_mut::<crate::shell::surfaces::ConnectionDetailDialog>();
    dlg.target = target_id.clone();
    dlg.detail = cached;
    dlg.scroll = 0;
    app.send_intent(AgentRequest::QueryConnectionDetail {
        id: target_id,
        force_refresh: false,
    });
}

pub(crate) fn handle_config_activate(app: &mut App) {
    if app.current_scene() != SceneKind::Settings {
        return;
    }
    let Some(page) = app.active_settings_page() else {
        return;
    };
    match app.surfaces.config_focus {
        crate::shell::overlays::ConfigFocus::Categories => {
            app.surfaces.config_focus = crate::shell::overlays::ConfigFocus::Detail;
            if page.is_appearance() {
                app.surfaces.config_detail_index =
                    crate::shell::config::color_scheme_index(&app.surfaces.color_scheme);
            } else {
                app.surfaces.config_detail_index = 0;
            }
        }
        crate::shell::overlays::ConfigFocus::Detail => match &page.id {
            nuo_view::views::SettingsCategoryId::Appearance => {
                if app.surfaces.profile.supports_color_themes() {
                    let schemes = crate::shell::config::available_color_schemes();
                    let sel_idx = app.surfaces.config_detail_index % schemes.len().max(1);
                    if let Some(scheme) = schemes.get(sel_idx) {
                        let name = &scheme.id;
                        app.surfaces.color_scheme = name.to_string();
                        app.surfaces.theme = crate::shell::config::resolve_theme_with_profile(
                            name.as_ref(),
                            &app.surfaces.custom_color_scheme,
                            &app.surfaces.profile,
                        );
                        app.send_intent(AgentRequest::UpdateTuiColorScheme {
                            name: app.surfaces.color_scheme.clone(),
                            custom: serde_json::to_value(&app.surfaces.custom_color_scheme)
                                .unwrap_or_default(),
                        });
                        app.save_tui_config();
                    }
                }
            }
            nuo_view::views::SettingsCategoryId::Components => {
                use nuo_view::views::settings::components::{ComponentRowId, row_for_index};
                match row_for_index(app.surfaces.config_detail_index) {
                    Some(ComponentRowId::Reasoning) => {
                        let next = !nuo_view::tui_config::reasoning_default_expanded(
                            &app.session.tui_config,
                        );
                        if next {
                            app.session
                                .tui_config
                                .default_expanded
                                .insert(nuo_view::tui_config::THINKING_KEY.to_string(), true);
                        } else {
                            app.session
                                .tui_config
                                .default_expanded
                                .remove(nuo_view::tui_config::THINKING_KEY);
                        }
                        app.viewport.reasoning_default_expanded = next;
                        app.save_tui_config();
                    }
                    Some(ComponentRowId::Tool(component)) => {
                        let next = !nuo_view::tui_config::tool_default_expanded(
                            &app.session.tui_config,
                            component.primary_name(),
                        );
                        nuo_view::tui_config::set_component_default_expanded(
                            &mut app.session.tui_config,
                            component,
                            next,
                        );
                        app.save_tui_config();
                    }
                    Some(ComponentRowId::AutoScroll) => {
                        app.viewport.expand_auto_scroll = !app.viewport.expand_auto_scroll;
                        app.session.tui_config.expand_auto_scroll = app.viewport.expand_auto_scroll;
                        app.save_tui_config();
                    }
                    None => {}
                }
            }
            nuo_view::views::SettingsCategoryId::Plugin { plugin, group } => {
                activate_plugin_field(app, plugin, group);
            }
            nuo_view::views::SettingsCategoryId::System => {}
        },
    }
}

/// Activate the selected row of a plugin settings page.
///
/// The row list is the page's visible fields, in schema order — the same list
/// the renderer draws — so the cursor can never address a different field than
/// the one under it.
fn activate_plugin_field(app: &mut App, plugin: &str, group: &str) {
    use nuo_protocol::PluginConfigFieldKind;

    let Some(view) = app
        .surfaces
        .plugin_configs
        .iter()
        .find(|view| view.plugin_id == plugin)
        .cloned()
    else {
        return;
    };
    let fields = nuo_view::views::settings::plugin::visible_fields(&view, group);
    let Some(field) = fields
        .get(app.surfaces.config_detail_index)
        .copied()
        .cloned()
    else {
        return;
    };
    let target = format!("plugin_config:{plugin}:{}", field.id);
    match field.kind {
        PluginConfigFieldKind::Enum => {
            let current = view
                .values
                .get(&field.id)
                .and_then(|value| value.as_str())
                .unwrap_or_default()
                .to_string();
            let dropdown =
                nuo_view::views::settings::plugin::build_option_dropdown(&field, &current, &target);
            let anchor = if let Some(target_rect) = app.surfaces.config_selected_rect {
                nuo_ui_primitives::components::dropdown::DropdownAnchor::anchored(
                    target_rect,
                    nuo_ui_primitives::components::dropdown::DropdownPlacement::Auto,
                )
            } else {
                nuo_ui_primitives::components::dropdown::DropdownAnchor::center_screen()
            };
            app.surfaces.config_dropdown = Some((dropdown, anchor));
        }
        PluginConfigFieldKind::Number => {
            let current = view
                .values
                .get(&field.id)
                .and_then(|value| value.as_f64())
                .unwrap_or_else(|| field.min.unwrap_or(0.0));
            let next = nuo_view::views::settings::plugin::next_number_value(&field, current);
            // An integral step is stored as an integer so a hand-edited
            // `agent.toml` reads `timeout_secs = 25`, not `25.0`.
            let value = if next.fract() == 0.0 {
                serde_json::json!(next as i64)
            } else {
                serde_json::json!(next)
            };
            send_plugin_value(app, plugin, view.revision, &field.id, value);
        }
        PluginConfigFieldKind::Bool => {
            let current = view
                .values
                .get(&field.id)
                .and_then(|value| value.as_bool())
                .unwrap_or(false);
            send_plugin_value(
                app,
                plugin,
                view.revision,
                &field.id,
                serde_json::json!(!current),
            );
        }
        PluginConfigFieldKind::Secret | PluginConfigFieldKind::Text => {
            // A secret is edited blank (the stored value is never echoed back);
            // a text field opens on its current value.
            let initial = if field.is_secret() {
                String::new()
            } else {
                view.values
                    .get(&field.id)
                    .and_then(|value| value.as_str())
                    .unwrap_or_default()
                    .to_string()
            };
            app.surfaces.surfaces.present_sheet(SheetKind::ModelEditor);
            app.provider_editor.editor_target = Some(target);
            app.provider_editor.editor_model = field.label.clone();
            app.provider_editor.editor_key.clear();
            app.provider_editor.editor_field = 0;
            app.composer.input = initial;
            app.set_cursor(app.composer.input.len());
        }
    }
}

/// Send one plugin setting change, returning the revision the client saw.
pub(crate) fn send_plugin_value(
    app: &mut App,
    plugin: &str,
    expected_revision: u64,
    field_id: &str,
    value: serde_json::Value,
) {
    app.send_intent(AgentRequest::UpdatePluginConfig(Box::new(
        nuo_protocol::PluginConfigUpdate {
            plugin_id: plugin.to_string(),
            expected_revision,
            values: std::collections::BTreeMap::from([(field_id.to_string(), value)]),
            secrets: Vec::new(),
        },
    )));
}

pub(crate) fn cycle_tri_state(v: Option<bool>) -> Option<bool> {
    match v {
        None => Some(true),
        Some(true) => Some(false),
        Some(false) => None,
    }
}
use nuo_view::providers::LoginDefaults;

//! Generic settings pages for plugins that declare a configuration schema.
//!
//! Nothing here names a plugin, a field or a vendor. A page is one
//! `(plugin, group)` pair taken from the [`PluginConfigView`] snapshot a server
//! sent; the rows are the group's currently visible fields, in schema order;
//! the controls are chosen by the field's declared kind. Adding a configurable
//! plugin therefore needs no client change at all.

use graticule_canvas::{Frame, Line, Modifier, Rect, Span, Style};
use nuo_protocol::{PluginConfigField, PluginConfigFieldKind, PluginConfigView};

use super::{ScrollableRects, SettingsProps, render_scrollable_indexed};

/// The dropdown a settings client opens for an `enum` field: one item per
/// declared option, with the current value preselected.
pub fn build_option_dropdown(
    field: &PluginConfigField,
    current: &str,
    context: &str,
) -> nuo_ui_primitives::components::dropdown::DropdownState<String> {
    use nuo_ui_primitives::components::dropdown::{DropdownItem, DropdownState};

    let items = field
        .options
        .iter()
        .map(|option| {
            DropdownItem::new(option.id.clone(), option.label.clone(), option.id.clone())
                .with_description(option.description.clone())
        })
        .collect();
    let mut state = DropdownState::new(Some(format!("Select {}", field.label)), items)
        .with_context(context.to_string());
    state.select_by_id(current);
    state
}

/// The number a `number` field steps to next: one declared step forward,
/// wrapping back to `min` when it would pass `max`.
pub fn next_number_value(field: &PluginConfigField, current: f64) -> f64 {
    let step = field.step.unwrap_or(1.0).max(f64::MIN_POSITIVE);
    let next = current + step;
    match field.max {
        Some(max) if next > max => field.min.unwrap_or(current),
        _ => next,
    }
}

/// The fields of one group that currently apply, in declaration order — the
/// rows of that page. The shell walks the same list to resolve which field the
/// cursor is on, so the rendered rows and the activatable rows cannot drift.
pub fn visible_fields<'a>(
    view: &'a PluginConfigView,
    group: &'a str,
) -> Vec<&'a PluginConfigField> {
    view.visible_fields(group).collect()
}

/// The text a row shows for `field`'s current value.
pub fn field_value_text(view: &PluginConfigView, field: &PluginConfigField) -> String {
    match field.kind {
        PluginConfigFieldKind::Secret => secret_label(view, field).to_string(),
        PluginConfigFieldKind::Enum => {
            let Some(current) = view.values.get(&field.id).and_then(|value| value.as_str()) else {
                return "Not configured".to_string();
            };
            field
                .option(current)
                .map(|option| option.label.clone())
                .unwrap_or_else(|| current.to_string())
        }
        PluginConfigFieldKind::Number => {
            let number = view.values.get(&field.id).and_then(|value| value.as_f64());
            match (number, field.unit.as_deref()) {
                (Some(number), Some(unit)) => format!("{} {unit}", format_number(number)),
                (Some(number), None) => format_number(number),
                (None, _) => "Not configured".to_string(),
            }
        }
        PluginConfigFieldKind::Bool => match view.values.get(&field.id).and_then(|v| v.as_bool()) {
            Some(true) => "On".to_string(),
            Some(false) => "Off".to_string(),
            None => "Not configured".to_string(),
        },
        PluginConfigFieldKind::Text => view
            .values
            .get(&field.id)
            .and_then(|value| value.as_str())
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .unwrap_or("Not configured")
            .to_string(),
    }
}

/// The short status word a row carries beside its value.
pub fn field_badge(view: &PluginConfigView, field: &PluginConfigField) -> &'static str {
    if field.is_secret() {
        return match field.required {
            true => "Required",
            false => "Optional",
        };
    }
    if field.required {
        return if view.satisfied(field) {
            "Ready"
        } else {
            "Required"
        };
    }
    ""
}

fn secret_label(view: &PluginConfigView, field: &PluginConfigField) -> &'static str {
    use nuo_protocol::PluginSecretState;
    match view.secrets.get(&field.id) {
        Some(PluginSecretState::Environment) => "Provided by environment",
        Some(PluginSecretState::Stored) => "Stored securely",
        _ if field.required => "Missing",
        _ => "Not configured",
    }
}

fn format_number(number: f64) -> String {
    if number.fract() == 0.0 {
        format!("{number:.0}")
    } else {
        format!("{number}")
    }
}

/// The help line of a selected row: what activating it does.
pub fn field_action_hint(field: &PluginConfigField) -> &'static str {
    match field.kind {
        PluginConfigFieldKind::Enum => "Enter to select an option",
        PluginConfigFieldKind::Secret => "Enter to set or clear the secret",
        PluginConfigFieldKind::Text => "Enter to edit the value",
        PluginConfigFieldKind::Number => "Enter to step the value",
        PluginConfigFieldKind::Bool => "Enter to toggle",
    }
}

/// Draw one plugin configuration page.
pub(super) fn draw_plugin_detail(
    frame: &mut Frame,
    body: Rect,
    props: &mut SettingsProps<'_>,
    focused: bool,
    plugin: &str,
    group: &str,
) -> ScrollableRects {
    let Some(view) = props
        .plugin_configs
        .iter()
        .find(|view| view.plugin_id == plugin)
    else {
        return render_scrollable_indexed(
            frame,
            body,
            vec![Line::from(Span::styled(
                format!("Plugin `{plugin}` is not installed."),
                Style::default().fg(props.theme.muted()),
            ))],
            props.detail_scroll,
            None,
            &[],
            props.theme,
        );
    };

    let mut lines = vec![
        Line::from(Span::styled(
            format!("   Server plugin  {plugin}"),
            Style::default().fg(props.theme.muted()),
        )),
        Line::from(""),
    ];
    let mut selectable: Vec<(usize, usize)> = Vec::new();
    let mut selected_line = None;

    let visible = visible_fields(view, group);
    for (index, field) in visible.iter().enumerate() {
        push_row(
            &mut lines,
            &mut selectable,
            &mut selected_line,
            index,
            props.detail_index,
            focused,
            &field.label,
            &field_value_text(view, field),
            field_badge(view, field),
            field_action_hint(field),
            props,
        );
    }

    if visible.is_empty() {
        lines.push(Line::from(Span::styled(
            "This plugin declares no settings for this page.",
            Style::default().fg(props.theme.muted()),
        )));
    }

    // Readiness is a statement about the whole page, so it is stated once,
    // after the rows, naming what is still missing.
    if !view.group_ready(group) {
        let missing: Vec<&str> = view
            .schema
            .fields_in(group)
            .filter(|field| {
                field.required && view.schema.visible(field, &view.values) && !view.satisfied(field)
            })
            .map(|field| field.label.as_str())
            .collect();
        if !missing.is_empty() {
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                format!(
                    "Needs setup: {} — the tools this page configures stay unavailable until it is set.",
                    missing.join(", ")
                ),
                Style::default().fg(props.theme.muted()),
            )));
        }
    }

    render_scrollable_indexed(
        frame,
        body,
        lines,
        props.detail_scroll,
        selected_line,
        &selectable,
        props.theme,
    )
}

#[allow(clippy::too_many_arguments)]
fn push_row(
    lines: &mut Vec<Line<'static>>,
    selectable: &mut Vec<(usize, usize)>,
    selected_line: &mut Option<usize>,
    index: usize,
    selected_index: usize,
    focused: bool,
    label: &str,
    value: &str,
    badge: &str,
    help: &str,
    props: &SettingsProps<'_>,
) {
    let selected = index == selected_index;
    if selected {
        *selected_line = Some(lines.len());
    }
    selectable.push((index, lines.len()));

    let banded = props.hover_index == Some(index) || (selected && focused);
    let band = if banded {
        props.theme.row_hover_band(&[])
    } else {
        graticule_canvas::Color::Reset
    };

    lines.push(
        Line::from(vec![
            Span::raw("    "),
            Span::styled(
                format!("{label:<18}"),
                Style::default()
                    .fg(props.theme.band_text(
                        band,
                        if selected && focused {
                            props.theme.brand()
                        } else {
                            props.theme.fg()
                        },
                    ))
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                value.to_string(),
                Style::default().fg(props.theme.band_text(band, props.theme.fg())),
            ),
            Span::raw("  "),
            Span::styled(
                badge.to_string(),
                Style::default().fg(props.theme.band_text(
                    band,
                    if badge == "Ready" || badge == "Optional" {
                        props.theme.ok()
                    } else {
                        props.theme.dim()
                    },
                )),
            ),
        ])
        .style(Style::default().bg(band)),
    );
    if selected && focused {
        lines.push(Line::from(vec![
            Span::raw("       "),
            Span::styled(help.to_string(), Style::default().fg(props.theme.muted())),
        ]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nuo_protocol::{
        PluginConfigCondition, PluginConfigGroup, PluginConfigOption, PluginConfigSchema,
        PluginSecretState,
    };
    use serde_json::json;
    use std::collections::BTreeMap;

    fn field(
        id: &str,
        kind: PluginConfigFieldKind,
        default: Option<serde_json::Value>,
        required: bool,
    ) -> PluginConfigField {
        PluginConfigField {
            id: id.into(),
            group: "main".into(),
            label: id.into(),
            description: String::new(),
            kind,
            default,
            options: Vec::new(),
            min: None,
            max: None,
            step: None,
            unit: None,
            env: None,
            when: None,
            required,
        }
    }

    fn view() -> PluginConfigView {
        let mut provider = field(
            "backend",
            PluginConfigFieldKind::Enum,
            Some(json!("keyless")),
            false,
        );
        provider.options = vec![
            PluginConfigOption {
                id: "keyless".into(),
                label: "Keyless".into(),
                description: String::new(),
            },
            PluginConfigOption {
                id: "hosted".into(),
                label: "Hosted".into(),
                description: String::new(),
            },
        ];
        let mut token = field("hosted.token", PluginConfigFieldKind::Secret, None, true);
        token.when = Some(PluginConfigCondition {
            field: "backend".into(),
            equals: json!("hosted"),
        });
        let mut timeout = field(
            "timeout_secs",
            PluginConfigFieldKind::Number,
            Some(json!(20)),
            false,
        );
        timeout.min = Some(1.0);
        timeout.max = Some(120.0);
        timeout.step = Some(5.0);
        timeout.unit = Some("s".into());
        let schema = PluginConfigSchema {
            groups: vec![PluginConfigGroup {
                id: "main".into(),
                title: "Main".into(),
                description: String::new(),
            }],
            fields: vec![provider, token, timeout],
        };
        PluginConfigView {
            plugin_id: "demo".into(),
            revision: 0,
            values: schema.defaults(),
            secrets: BTreeMap::new(),
            schema,
        }
    }

    #[test]
    fn a_number_steps_forward_and_wraps_at_the_declared_maximum() {
        let view = view();
        let field = view.field("timeout_secs").unwrap();
        assert_eq!(next_number_value(field, 20.0), 25.0);
        assert_eq!(next_number_value(field, 120.0), 1.0, "wraps to min");
    }

    #[test]
    fn an_enum_dropdown_lists_every_declared_option() {
        let view = view();
        let field = view.field("backend").unwrap();
        let dropdown = build_option_dropdown(field, "hosted", "plugin_config:demo:backend");
        assert_eq!(dropdown.items.len(), 2);
        assert_eq!(
            dropdown.context.as_deref(),
            Some("plugin_config:demo:backend")
        );
    }

    #[test]
    fn rows_are_the_visible_fields_of_the_group() {
        let view = view();
        assert_eq!(visible_fields(&view, "main").len(), 2);
        let mut view = view;
        view.values.insert("backend".into(), json!("hosted"));
        assert_eq!(visible_fields(&view, "main").len(), 3);
    }

    #[test]
    fn values_and_badges_render_from_the_declared_kind() {
        let view = view();
        let backend = view.field("backend").unwrap();
        assert_eq!(field_value_text(&view, backend), "Keyless", "enum label");
        let timeout = view.field("timeout_secs").unwrap();
        assert_eq!(field_value_text(&view, timeout), "20 s");

        let mut missing = view.clone();
        missing.values.insert("backend".into(), json!("hosted"));
        missing
            .secrets
            .insert("hosted.token".into(), PluginSecretState::Stored);
        let token = missing.clone().field("hosted.token").cloned().unwrap();
        assert_eq!(field_badge(&missing, &token), "Required");
        assert_eq!(field_value_text(&missing, &token), "Stored securely");
    }
}

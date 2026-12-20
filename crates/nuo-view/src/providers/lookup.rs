//! Template lookups, labels, and editor field selection.

use super::*;

/// Resolve either a server-supplied template or the standalone `custom`
/// template by its **provider id**.
pub fn connection_definition<'a>(
    templates: &'a [ConnectionTemplate],
    provider: &str,
) -> Option<&'a ConnectionTemplate> {
    if provider == CUSTOM_TEMPLATE.id.as_str() {
        return Some(&CUSTOM_TEMPLATE);
    }
    templates.iter().find(|t| t.id == provider)
}

/// The editor header title for a create-mode connection — the label of the
/// template the flow was seeded from, falling back to a generic header.
pub fn provider_label_for(templates: &[ConnectionTemplate], provider: Option<&str>) -> String {
    let Some(provider) = provider else {
        return "＋ Add connection".to_string();
    };
    if provider == CUSTOM_TEMPLATE.id.as_str() {
        return CUSTOM_TEMPLATE.label.clone();
    }
    connection_definition(templates, provider)
        .map(|t| t.label.clone())
        .unwrap_or_else(|| "＋ Add connection".to_string())
}

/// The ordered editor fields shown when **editing** an existing connection.
pub fn edit_fields(curated: bool, auth: ConnectionAuth) -> Vec<CustomField> {
    if auth.is_negotiated() {
        vec![CustomField::Name, CustomField::Budget]
    } else if curated {
        vec![CustomField::Name, CustomField::Token, CustomField::Budget]
    } else {
        vec![
            CustomField::Name,
            CustomField::BaseUrl,
            CustomField::Token,
            CustomField::Protocol,
            CustomField::Budget,
        ]
    }
}

/// Whether a protocol's model set is *closed*: the candidate list is the full,
/// fixed set and the add-model overlay must NOT offer a free-text fallback.
#[cfg(test)]
pub fn protocol_model_set_closed(protocol_wire: &str) -> bool {
    protocol_wire == WireProtocol::GoogleGenerateContent.as_str()
}

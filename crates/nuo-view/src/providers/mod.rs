//! Snapshot-driven provider/model picker filter & sort logic.
//!
//! The pickers render directly from [`nuo_protocol::ProviderPickerSnapshot`] — one
//! [`nuo_protocol::ProviderPickerRow`] per provider the harness knows how to
//! drive, carrying the display name, the served model ids, the active model, and
//! the live per-user signals (favorite, key-ready, last-used). Built-in and
//! user-defined providers share this single path, so a custom provider added via
//! the editor shows up like any built-in (there is no separate static table).
//!
//! Two surfaces read the same snapshot:
//!
//! - **Connections** (`/connections`): [`providers_filtered_from`] builds the
//!   provider-instance list — the management surface (favorite, edit, delete,
//!   add). Activating a provider activates its current model.
//! - **Models** (`/models`, `Ctrl+M`): [`models_flat_filtered_from`] builds a
//!   **flat** list of every (provider, model) pair — the daily-driver switch
//!   surface. There is no drilling: one row per pair, Enter activates. The
//!   list is grouped into three labeled sections (Favorites → Recent → All
//!   models; see [`ModelSection`]), and [`models_body_lines`] maps the flat
//!   row indices onto the body's line geometry for the renderer.
use nuo_protocol::{ConnectionAuth, ConnectionTemplateSpec, ProviderPickerSnapshot, WireProtocol};

use nuo_ui_primitives::fuzzy;

/// One editable field of the provider editor. The visible set is chosen by the
/// active [`ConnectionTemplate`] (create) or the edited connection's provider
/// (edit), rather than a fixed five-field form. Provider-owned model collections
/// arrive from the server's provider-spec projection; this view layer only
/// renders them and never maintains a parallel vendor table.
///
/// Reasoning (effort/thinking) is intentionally NOT a provider-editor field —
/// moved it to the per-model `e` editor in the Models picker, so a
/// provider is created/authed here and its models are reasoned with (or not)
/// individually.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CustomField {
    Name,
    BaseUrl,
    Token,
    Model,
    Protocol,
    Budget,
}

/// A curated starting point for adding a connection — the creation-time
/// template. A template is consumed when the connection is
/// created and never persisted as identity; the created connection records
/// only the [`Self::id`] as its `provider` (a model provider names a service
/// surface). Curated templates lock the wire protocol and seed
/// their model list; the standalone `custom` template exposes protocol, model,
/// and request identity in its editor. Technical fields are projected from the
/// server's `ConnectionTemplateSpec`; the UI owns only presentation prose.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConnectionTemplate {
    /// The **model provider id** this template creates a connection for
    /// (`"openai"`, `"chatgpt-plan"`, `"custom"`, …). MUST match the
    /// matching provider spec id 1:1 and never change once shipped: it is
    /// persisted as the connection's `provider` and is the join key the catalog
    /// resolves models with.
    pub id: String,
    /// List label, e.g. `"Custom Anthropic (Claude relay)"`.
    pub label: String,
    /// One-sentence description shown wrapped under the label in the chooser's
    /// focused row.
    pub description: String,
    /// Default wire protocol for the created connection, sent in
    /// `AgentRequest::AddConnection` as `protocol: Some(..)` **only** for the
    /// `custom` provider; a curated provider owns its wire and is created with
    /// `protocol: None`.
    pub protocol: WireProtocol,
    /// Models seeded as channels. Empty means the user enters one via the Model
    /// field (templates can opt in when they need one).
    pub models: Vec<String>,
    /// Whether the editor shows a Base URL field (false for native Google).
    pub needs_url: bool,
    /// Placeholder shown in the Base URL field — the full endpoint shape.
    pub url_hint: String,
    /// Whether the editor exposes a free-text Model field. Most templates seed
    /// `models`; open protocols can still add arbitrary model ids later.
    pub needs_model: bool,
    /// A concrete endpoint pre-filled into the Base URL field on open
    /// (create mode), so a service-specific template works without the user
    /// typing the host.
    pub default_url: Option<String>,
    /// Template-specific user agent. Most providers use the default agent, but
    /// the coding-plan endpoints validate this header.
    pub user_agent: Option<String>,
    /// How connections created from this template authenticate.
    pub auth: ConnectionAuth,
    /// Preferred OAuth login method declared by the surface.
    pub default_login_method: Option<nuo_protocol::LoginMethod>,
}

impl ConnectionTemplate {
    /// Use the server's display name for both OAuth prompts and new connections.
    pub fn oauth_label<'a>(templates: &'a [Self], auth: &'a ConnectionAuth) -> Option<&'a str> {
        let provider = auth.negotiated_provider()?;
        Some(
            templates
                .iter()
                .find(|template| template.id == provider)
                .map(|template| template.label.as_str())
                .filter(|label| !label.trim().is_empty())
                .unwrap_or(provider),
        )
    }

    /// Project a server-supplied template into the view layer.
    #[must_use]
    pub fn from_spec(spec: &ConnectionTemplateSpec) -> Self {
        let url_hint = spec.default_url.clone().unwrap_or_default();
        Self {
            id: spec.id.clone(),
            label: spec.label.clone(),
            description: spec.description.clone(),
            protocol: spec.protocol,
            models: spec.models.clone(),
            needs_url: false,
            url_hint,
            needs_model: false,
            default_url: spec.default_url.clone(),
            user_agent: spec.user_agent.clone(),
            auth: spec.auth.clone(),
            default_login_method: spec.default_login_method,
        }
    }

    /// The generic bring-your-own-endpoint template. It is client-owned
    /// presentation because it describes no vendor surface.
    #[must_use]
    pub fn custom() -> Self {
        Self {
            id: "custom".to_string(),
            label: "Custom connection".to_string(),
            description: "Any endpoint you bring — a custom gateway, local runtime, or relay; you set the base URL, protocol, and key.".to_string(),
            protocol: WireProtocol::OpenAiChatCompletions,
            models: Vec::new(),
            needs_url: true,
            url_hint: "https://relay.example.com/v1/chat/completions".to_string(),
            needs_model: true,
            default_url: None,
            user_agent: None,
            auth: ConnectionAuth::Static,
            default_login_method: None,
        }
    }

    /// The title the template chooser sorts and keys rows by.
    pub fn display_title(&self) -> &str {
        &self.label
    }

    /// The ordered, visible editor fields for this template (create mode).
    /// OAuth templates only ask for the connection name (auth already completed).
    pub fn fields(&self) -> Vec<CustomField> {
        if self.auth.is_negotiated() {
            return vec![CustomField::Name];
        }
        if self.id == CUSTOM_TEMPLATE.id {
            return vec![
                CustomField::Name,
                CustomField::BaseUrl,
                CustomField::Token,
                CustomField::Model,
                CustomField::Protocol,
            ];
        }
        let mut fields = vec![CustomField::Name];
        if self.needs_url {
            fields.push(CustomField::BaseUrl);
        }
        fields.push(CustomField::Token);
        if self.needs_model {
            fields.push(CustomField::Model);
        }
        // No Effort/Thinking: made reasoning a per-model concern.
        fields
    }

    /// Whether selecting this template starts OAuth before the name editor.
    pub fn oauth_first(&self) -> bool {
        self.auth.is_negotiated()
    }
}

/// The connection templates offered when adding a connection, **sorted
/// alphabetically by title**. The chooser renders rows in this order and keys
/// `↑/↓` movement to it, so the declared order here IS the display order —
/// insert new entries at their sorted position, not at the end.
///
/// Every `id` is a **model provider id** and is persisted on the
/// created connection as `provider`.
mod filtering;
mod lookup;
mod presets;
mod ranking;

#[cfg(test)]
mod tests;

pub use self::filtering::*;
pub use self::lookup::*;
pub use self::presets::*;
pub use self::ranking::*;

/// Client-side fallback for choosing an OAuth login method when the surface
/// package did not declare one in a template.
pub trait LoginDefaults {
    fn default_login_method(&self) -> Option<nuo_protocol::LoginMethod>;
    fn supports_login_method(&self, method: nuo_protocol::LoginMethod) -> bool;
}

impl LoginDefaults for ConnectionAuth {
    fn default_login_method(&self) -> Option<nuo_protocol::LoginMethod> {
        self.is_negotiated()
            .then_some(nuo_protocol::LoginMethod::Device)
    }

    fn supports_login_method(&self, _method: nuo_protocol::LoginMethod) -> bool {
        self.is_negotiated()
    }
}

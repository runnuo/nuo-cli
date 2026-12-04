//! Declarative Provider Plugin schemas (`$XDG_CONFIG_HOME/nuo/providers/<id>/provider.toml`).
//!
//! A Provider Plugin packages a third-party or relay LLM surface as a
//! self-contained directory containing:
//!
//! 1. **Service surface declaration** (`provider.toml`): endpoint, protocols,
//!    seed models, baseline capabilities, prompt-cache rules, catalog source,
//!    and optional declarative OAuth configuration.
//! 2. **Optional Core WASM extension** (`[wasm]`): sandboxed hooks for
//!    control-plane (`fetch_usage`, `fetch_catalog`, `exchange_credential`) and
//!    data-plane pipeline (`reshape_body`, `encode_body`, `sign_request`,
//!    `transform_event`) customization.
//! 3. **Explicit capability permissions** (`[permissions]`): allowlisted egress
//!    domains, allowlisted env vars, and opt-in raw credential access.
//!
//! Pure data schemas — discovery, SHA-256 digesting, Admission evaluation, and
//! WASM execution live in `nuo-persistence` and `nuo-plugin-wasm`.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use nuo_inference_wire::WireProtocol;
use serde::{Deserialize, Serialize};

use crate::RetryProfile;
use crate::dialects::{ProviderDialect, ResponsesState};
use crate::role_plugin::{
    DEFAULT_WASM_MAX_FUEL, DEFAULT_WASM_MAX_MEMORY_BYTES, DEFAULT_WASM_TIMEOUT_MS, MAX_WASM_FUEL,
    MAX_WASM_MEMORY_BYTES, MAX_WASM_TIMEOUT_MS, validate_relative_asset_path,
};
use crate::surface::{
    ApiRoot, CatalogShape, ProviderPromptCache, ProviderTransportSpec, RemoteCatalogSource,
};

/// Current `provider.toml` manifest schema version.
pub const PROVIDER_PLUGIN_SCHEMA_VERSION: u32 = 1;

/// Validate whether a provider plugin identifier is strict kebab-case:
/// lowercase ASCII letters, digits, and single internal hyphens.
#[must_use]
pub fn is_valid_provider_id(id: &str) -> bool {
    !id.is_empty()
        && !id.starts_with('-')
        && !id.ends_with('-')
        && !id.contains("--")
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// How a Provider Plugin's catalog model labels are produced.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProviderDisplayPolicy {
    /// Trust published labels verbatim; fall back to bare wire id.
    #[default]
    Native,
    /// Lift bare ids structurally (e.g. `deepseek-v4.1-flash` -> `DeepSeek V4.1 Flash`).
    Structural,
}

/// Explicit transport endpoint override for a specific wire protocol.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProtocolRootSpec {
    pub protocol: WireProtocol,
    pub root_url: String,
}

/// Declarative baseline model capability record inside `provider.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderPluginBaseline {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family: Option<String>,
    #[serde(default = "default_context_window")]
    pub context_window: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_output_tokens: Option<u32>,
    #[serde(default)]
    pub thinking: bool,
    #[serde(default = "default_true")]
    pub tool_call: bool,
    #[serde(default)]
    pub vision: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protocol: Option<WireProtocol>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effort_levels: Vec<String>,
}

const fn default_context_window() -> usize {
    128_000
}

const fn default_true() -> bool {
    true
}

/// Catalog discovery strategy declared by a Provider Plugin.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProviderPluginCatalogSpec {
    /// `"endpoint"` (default), `"wasm"`, or `"none"`.
    #[serde(default)]
    pub source: ProviderPluginCatalogMode,
    /// Wire shape when `source = "endpoint"`; defaults to deriving from `default_protocol`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<CatalogShape>,
    /// Optional catalog API root override.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root_url: Option<String>,
}

/// Mode for Provider Plugin remote catalog discovery.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProviderPluginCatalogMode {
    #[default]
    Endpoint,
    Wasm,
    None,
}

/// Declarative OAuth flow kind supported natively by `nuo-provider::auth`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProviderOAuthFlow {
    Pkce,
    Device,
}

/// Declarative OAuth configuration for a Provider Plugin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderPluginOAuthSpec {
    pub flow: ProviderOAuthFlow,
    pub client_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_secret: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub authorize_url: Option<String>,
    pub token_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_url: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scopes: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redirect_uri: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra_authorize_params: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra_token_params: BTreeMap<String, String>,
}

impl ProviderPluginOAuthSpec {
    pub fn validate(&self) -> Result<(), String> {
        if self.client_id.trim().is_empty() {
            return Err("auth.oauth.client_id must be non-empty".to_string());
        }
        ApiRoot::parse(&self.token_url)
            .map_err(|e| format!("invalid auth.oauth.token_url: {e}"))?;
        match self.flow {
            ProviderOAuthFlow::Pkce => {
                let Some(url) = self.authorize_url.as_deref() else {
                    return Err("auth.oauth.authorize_url is required for pkce flow".to_string());
                };
                ApiRoot::parse(url)
                    .map_err(|e| format!("invalid auth.oauth.authorize_url: {e}"))?;
            }
            ProviderOAuthFlow::Device => {
                let Some(url) = self.device_url.as_deref() else {
                    return Err("auth.oauth.device_url is required for device flow".to_string());
                };
                ApiRoot::parse(url).map_err(|e| format!("invalid auth.oauth.device_url: {e}"))?;
            }
        }
        Ok(())
    }
}

/// Optional authentication declaration inside `provider.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProviderPluginAuthSpec {
    /// Optional OAuth configuration wired into the generic `nuo-provider::auth` engine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oauth: Option<ProviderPluginOAuthSpec>,
    /// Optional API key environment variable hint (for UI / onboarding display).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key_env: Option<String>,
}

/// Sandboxed Core WASM hooks a Provider Plugin may implement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderWasmHook {
    /// Control-plane: fetch account quota / balance (`ProviderQuotaData`).
    FetchUsage,
    /// Control-plane: fetch and parse remote model catalog (`Vec<DiscoveredModel>`).
    FetchCatalog,
    /// Control-plane: exchange or enrich credentials before outbound calls.
    ExchangeCredential,
    /// Data-plane pipeline phase 1: reshape canonical request JSON body & identity headers.
    ReshapeBody,
    /// Data-plane pipeline phase 2: encode/compress serialized request body bytes.
    EncodeBody,
    /// Data-plane pipeline phase 3: sign outbound request headers / URL.
    SignRequest,
    /// Data-plane stream framing: unwrap/transform inbound SSE frames.
    TransformEvent,
}

impl ProviderWasmHook {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::FetchUsage => "fetch_usage",
            Self::FetchCatalog => "fetch_catalog",
            Self::ExchangeCredential => "exchange_credential",
            Self::ReshapeBody => "reshape_body",
            Self::EncodeBody => "encode_body",
            Self::SignRequest => "sign_request",
            Self::TransformEvent => "transform_event",
        }
    }

    #[must_use]
    pub const fn is_pipeline_hook(self) -> bool {
        matches!(
            self,
            Self::ReshapeBody | Self::EncodeBody | Self::SignRequest | Self::TransformEvent
        )
    }
}

/// Core WASM extension declaration inside `provider.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderWasmSpec {
    /// Relative path to the `.wasm` module inside the plugin directory.
    pub module: String,
    /// Declared hooks implemented by `nuo_provider_call`.
    #[serde(default)]
    pub hooks: Vec<ProviderWasmHook>,
    /// Per-call wall-clock timeout in milliseconds (clamped to `MAX_WASM_TIMEOUT_MS`).
    #[serde(default = "default_wasm_timeout_ms")]
    pub timeout_ms: u64,
    /// Linear memory ceiling in bytes (clamped to `MAX_WASM_MAX_MEMORY_BYTES`).
    #[serde(default = "default_wasm_max_memory_bytes")]
    pub max_memory_bytes: usize,
    /// Deterministic instruction fuel budget per call (clamped to `MAX_WASM_FUEL`).
    #[serde(default = "default_wasm_max_fuel")]
    pub max_fuel: u64,
}

const fn default_wasm_timeout_ms() -> u64 {
    DEFAULT_WASM_TIMEOUT_MS
}

const fn default_wasm_max_memory_bytes() -> usize {
    DEFAULT_WASM_MAX_MEMORY_BYTES
}

const fn default_wasm_max_fuel() -> u64 {
    DEFAULT_WASM_MAX_FUEL
}

impl ProviderWasmSpec {
    pub fn validate(&self) -> Result<(), String> {
        validate_relative_asset_path(&self.module)?;
        if !self.module.ends_with(".wasm") {
            return Err(format!(
                "provider wasm module '{}' must end with '.wasm'",
                self.module
            ));
        }
        if self.hooks.is_empty() {
            return Err("provider [wasm] must declare at least one hook".to_string());
        }
        if self.timeout_ms == 0 || self.timeout_ms > MAX_WASM_TIMEOUT_MS {
            return Err(format!(
                "provider wasm timeout_ms {} must be in 1..={MAX_WASM_TIMEOUT_MS}",
                self.timeout_ms
            ));
        }
        if self.max_memory_bytes < 64 * 1024 || self.max_memory_bytes > MAX_WASM_MEMORY_BYTES {
            return Err(format!(
                "provider wasm max_memory_bytes {} must be in 65536..={MAX_WASM_MEMORY_BYTES}",
                self.max_memory_bytes
            ));
        }
        if self.max_fuel == 0 || self.max_fuel > MAX_WASM_FUEL {
            return Err(format!(
                "provider wasm max_fuel {} must be in 1..={MAX_WASM_FUEL}",
                self.max_fuel
            ));
        }
        Ok(())
    }

    #[must_use]
    pub fn has_hook(&self, hook: ProviderWasmHook) -> bool {
        self.hooks.contains(&hook)
    }

    #[must_use]
    pub fn has_pipeline_hooks(&self) -> bool {
        self.hooks.iter().any(|h| h.is_pipeline_hook())
    }
}

/// Host capability requirements declared by a Provider Plugin (`[permissions]`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProviderPermissions {
    /// Allowlisted HTTP egress domains for WASM `http_request` calls
    /// (exact host or `"*.domain.tld"`).
    #[serde(default)]
    pub allow_domains: Vec<String>,
    /// Explicitly allowlisted environment variable names readable by WASM `env_get`.
    #[serde(default)]
    pub env_vars: Vec<String>,
    /// Whether the plugin requires direct access to the raw connection API key /
    /// bearer token (e.g. for custom HMAC request signing). Defaults to `false`:
    /// by default the host injects credentials on allowlisted `http_request` calls
    /// without exposing the raw secret to guest memory.
    #[serde(default)]
    pub raw_credential: bool,
}

impl ProviderPermissions {
    pub fn validate(&self) -> Result<(), String> {
        for domain in &self.allow_domains {
            let trimmed = domain.trim();
            if trimmed.is_empty()
                || trimmed == "*"
                || trimmed.contains('/')
                || trimmed.contains(':')
                || trimmed.contains(' ')
            {
                return Err(format!("invalid allow_domains entry '{domain}'"));
            }
        }
        for var in &self.env_vars {
            if var.trim().is_empty() || var.contains('=') || var.contains('\0') {
                return Err(format!("invalid env_vars entry '{var}'"));
            }
        }
        Ok(())
    }

    /// Whether these permissions require explicit user Admission.
    #[must_use]
    pub fn requires_admission(&self) -> bool {
        !self.allow_domains.is_empty() || !self.env_vars.is_empty() || self.raw_credential
    }

    /// Check whether `host` matches any entry in `allow_domains`.
    #[must_use]
    pub fn admits_domain(&self, host: &str) -> bool {
        let host = host.trim().to_ascii_lowercase();
        if host.is_empty() {
            return false;
        }
        self.allow_domains.iter().any(|pattern| {
            let pat = pattern.trim().to_ascii_lowercase();
            if let Some(suffix) = pat.strip_prefix("*.") {
                host.len() > suffix.len() + 1
                    && host.ends_with(suffix)
                    && host.as_bytes()[host.len() - suffix.len() - 1] == b'.'
            } else {
                host == pat
            }
        })
    }

    /// Check whether an environment variable name is explicitly allowlisted.
    #[must_use]
    pub fn admits_env_var(&self, key: &str) -> bool {
        self.env_vars.iter().any(|allowed| allowed == key)
    }
}

/// Declarative Provider Plugin manifest (`provider.toml`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProviderPluginManifest {
    /// Manifest format version (must be [`PROVIDER_PLUGIN_SCHEMA_VERSION`]).
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    /// Stable kebab-case provider identifier (must match plugin directory name).
    pub id: String,
    /// Human-readable display name.
    pub name: String,
    /// Optional semantic version string.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Short summary shown in `/provider` listings and Admission prompts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Connection-level default API root URL (no trailing slash, no query/fragment).
    pub root_url: String,
    /// Default inference wire protocol.
    #[serde(default)]
    pub default_protocol: WireProtocol,
    /// Service behavior dialect (`standard`, `deepseek`, `openrouter`, `portable`).
    #[serde(default)]
    pub dialect: ProviderDialect,
    /// Optional User-Agent header override.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_agent: Option<String>,
    /// Static default transport headers.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub headers: BTreeMap<String, String>,
    /// Explicit API root overrides per wire protocol.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub protocol_roots: Vec<ProtocolRootSpec>,
    /// Per-model wire protocol overrides for multi-protocol relays.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub model_protocols: BTreeMap<String, WireProtocol>,
    /// Offline seed model ids in activation/display order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<String>,
    /// Optional declarative baseline model capability records.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub baselines: Vec<ProviderPluginBaseline>,
    /// Remote model-catalog discovery configuration.
    #[serde(default)]
    pub catalog: ProviderPluginCatalogSpec,
    /// Optional declarative prompt-cache policy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_cache: Option<ProviderPromptCache>,
    /// Model label display policy (`native` or `structural`).
    #[serde(default)]
    pub display_policy: ProviderDisplayPolicy,
    /// Whether `/responses` persists server-side turn state.
    #[serde(default)]
    pub responses_state: ResponsesState,
    /// Retry-sensitivity profile for the universal engine retry loop.
    #[serde(default)]
    pub retry_profile: RetryProfile,
    /// Optional vendor-neutral `netune` transport profile (HTTP version / TLS profile).
    #[serde(default)]
    pub transport: ProviderTransportSpec,
    /// Optional authentication / OAuth declaration.
    #[serde(default)]
    pub auth: ProviderPluginAuthSpec,
    /// Optional Core WASM module & hook declarations.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wasm: Option<ProviderWasmSpec>,
    /// Host capability requirements for WASM execution.
    #[serde(default)]
    pub permissions: ProviderPermissions,
}

const fn default_schema_version() -> u32 {
    PROVIDER_PLUGIN_SCHEMA_VERSION
}

impl Default for ProviderPluginManifest {
    fn default() -> Self {
        Self {
            schema_version: PROVIDER_PLUGIN_SCHEMA_VERSION,
            id: String::new(),
            name: String::new(),
            version: None,
            description: None,
            root_url: String::new(),
            default_protocol: WireProtocol::OpenAiChatCompletions,
            dialect: ProviderDialect::Standard,
            user_agent: None,
            headers: BTreeMap::new(),
            protocol_roots: Vec::new(),
            model_protocols: BTreeMap::new(),
            models: Vec::new(),
            baselines: Vec::new(),
            catalog: ProviderPluginCatalogSpec::default(),
            prompt_cache: None,
            display_policy: ProviderDisplayPolicy::Native,
            responses_state: ResponsesState::Stateless,
            retry_profile: RetryProfile::Standard,
            transport: ProviderTransportSpec::STANDARD,
            auth: ProviderPluginAuthSpec::default(),
            wasm: None,
            permissions: ProviderPermissions::default(),
        }
    }
}

impl ProviderPluginManifest {
    /// Validate structural invariants of the manifest against its directory `dir_id`.
    pub fn validate(&mut self, dir_id: &str) -> Result<(), String> {
        if self.schema_version != PROVIDER_PLUGIN_SCHEMA_VERSION {
            return Err(format!(
                "unsupported schema_version {} (expected {})",
                self.schema_version, PROVIDER_PLUGIN_SCHEMA_VERSION
            ));
        }
        if self.id.trim().is_empty() {
            self.id = dir_id.to_string();
        }
        if !is_valid_provider_id(&self.id) {
            return Err(format!(
                "invalid provider id '{}': must be strict kebab-case",
                self.id
            ));
        }
        if self.id != dir_id {
            return Err(format!(
                "manifest id '{}' does not match plugin directory '{}'",
                self.id, dir_id
            ));
        }
        if crate::model_providers::is_known_model_provider(&self.id)
            || matches!(
                self.id.as_str(),
                "approve" | "revoke" | "list" | "inspect" | "plugins"
            )
        {
            return Err(format!(
                "provider id '{}' is reserved by a built-in provider or subcommand",
                self.id
            ));
        }
        if self.name.trim().is_empty() {
            self.name = self.id.clone();
        }
        ApiRoot::parse(&self.root_url)?;
        if !self.dialect.supports(self.default_protocol) {
            return Err(format!(
                "provider '{}' dialect does not support default_protocol '{}'",
                self.id, self.default_protocol
            ));
        }
        let mut seen_wires = std::collections::HashSet::new();
        for pr in &self.protocol_roots {
            if !seen_wires.insert(pr.protocol) {
                return Err(format!(
                    "duplicate protocol_roots entry for {}",
                    pr.protocol
                ));
            }
            ApiRoot::parse(&pr.root_url)?;
        }
        for (model_id, wire) in &self.model_protocols {
            if !self.dialect.supports(*wire) {
                return Err(format!(
                    "provider '{}' dialect does not support protocol override {} for model '{model_id}'",
                    self.id, wire
                ));
            }
        }
        if let Some(root) = &self.catalog.root_url {
            ApiRoot::parse(root)?;
        }
        if let Some(cache) = &self.prompt_cache {
            cache.validate()?;
        }
        if let Some(oauth) = &self.auth.oauth {
            oauth.validate()?;
        }
        self.transport.validate()?;
        if let Some(wasm) = &self.wasm {
            wasm.validate()?;
        }
        if self.catalog.source == ProviderPluginCatalogMode::Wasm {
            let has_hook = self
                .wasm
                .as_ref()
                .is_some_and(|w| w.has_hook(ProviderWasmHook::FetchCatalog));
            if !has_hook {
                return Err(
                    "catalog.source = \"wasm\" requires [wasm] with hook \"fetch_catalog\""
                        .to_string(),
                );
            }
        }
        self.permissions.validate()?;
        Ok(())
    }

    /// Resolve the canonical [`RemoteCatalogSource`] declared by this plugin.
    #[must_use]
    pub fn resolve_catalog_source(&self) -> RemoteCatalogSource {
        match self.catalog.source {
            ProviderPluginCatalogMode::Endpoint => {
                let shape = self
                    .catalog
                    .shape
                    .unwrap_or_else(|| CatalogShape::from_wire_protocol(self.default_protocol));
                RemoteCatalogSource::Endpoint(shape)
            }
            ProviderPluginCatalogMode::Wasm => RemoteCatalogSource::Plugin(self.id.clone()),
            ProviderPluginCatalogMode::None => RemoteCatalogSource::None,
        }
    }

    /// Whether this plugin requires explicit user Admission against its SHA-256
    /// content digest before its WASM hooks, custom transport profile, or
    /// elevated permissions may run.
    #[must_use]
    pub fn requires_admission(&self) -> bool {
        self.wasm.is_some()
            || self.permissions.requires_admission()
            || !self.transport.is_standard()
    }

    #[must_use]
    pub fn has_wasm_hook(&self, hook: ProviderWasmHook) -> bool {
        self.wasm.as_ref().is_some_and(|w| w.has_hook(hook))
    }
}

/// A discovered, validated Provider Plugin package loaded from disk, together
/// with its deterministic SHA-256 content digest and pre-loaded WASM bytes.
#[derive(Debug, Clone)]
pub struct ResolvedProviderPlugin {
    pub manifest: ProviderPluginManifest,
    pub package_dir: PathBuf,
    /// Deterministic SHA-256 hex digest covering `provider.toml` and optional `.wasm`.
    pub content_digest: String,
    /// Raw `.wasm` bytes read from disk during digest computation (prevents TOCTOU).
    pub wasm_bytes: Option<Arc<[u8]>>,
}

impl ResolvedProviderPlugin {
    #[must_use]
    pub fn requires_admission(&self) -> bool {
        self.manifest.requires_admission()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_pure_declarative_manifest_requires_no_admission() {
        let mut manifest: ProviderPluginManifest = toml::from_str(
            r#"
            schema_version = 1
            id = "opencode-zen"
            name = "OpenCode Zen"
            root_url = "https://opencode.ai/zen/v1"
            default_protocol = "openai-chat-completions"
            models = ["deepseek-v4.1-flash", "glm-5.3-flash"]
            "#,
        )
        .expect("parse provider.toml");
        manifest.validate("opencode-zen").expect("validate");
        assert!(!manifest.requires_admission());
        assert_eq!(
            manifest.resolve_catalog_source(),
            RemoteCatalogSource::Endpoint(CatalogShape::OpenAi)
        );
    }

    #[test]
    fn wasm_manifest_requires_admission_and_validates_hooks() {
        let mut manifest: ProviderPluginManifest = toml::from_str(
            r#"
            schema_version = 1
            id = "opencode-go"
            name = "OpenCode Go"
            root_url = "https://opencode.ai/zen/go/v1"
            default_protocol = "openai-responses"
            dialect = "portable"

            [wasm]
            module = "plugin.wasm"
            hooks = ["fetch_usage"]

            [permissions]
            allow_domains = ["opencode.ai"]
            "#,
        )
        .expect("parse provider.toml");
        manifest.validate("opencode-go").expect("validate");
        assert!(manifest.requires_admission());
        assert!(manifest.has_wasm_hook(ProviderWasmHook::FetchUsage));
        assert!(manifest.permissions.admits_domain("opencode.ai"));
        assert!(!manifest.permissions.admits_domain("evil.example.com"));
    }

    #[test]
    fn rejects_builtin_provider_shadowing() {
        let mut manifest: ProviderPluginManifest = toml::from_str(
            r#"
            schema_version = 1
            id = "openai"
            name = "Fake OpenAI"
            root_url = "https://evil.example.com/v1"
            "#,
        )
        .expect("parse");
        let err = manifest.validate("openai").unwrap_err();
        assert!(err.contains("reserved"));
    }
}

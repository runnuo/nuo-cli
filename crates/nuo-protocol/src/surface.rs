//! Provider service roots, transport profiles, and catalog declarations shared by configuration and routing.

/// Negotiated HTTP wire version preference for outbound provider transport.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HttpVersion {
    /// Default: allow HTTP/2 via ALPN with automatic fallback to HTTP/1.1.
    #[default]
    Auto,
    /// Force HTTP/1.1 only (`enable_http2 = false`).
    Http1Only,
}

/// Vendor-neutral transport identity profile executed by the `netune` network layer.
///
/// The default profile is completely standard (`HttpVersion::Auto`, stock `rustls`).
/// External Provider Plugins may opt into specific transport characteristics
/// (HTTP/1.1-only or a named `netune` TLS/H2 profile) without introducing any
/// vendor-specific branches in the host transport layer.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TransportProfile {
    /// Negotiated HTTP wire version (`auto` or `http1-only`).
    #[serde(default)]
    pub http_version: HttpVersion,
    /// Optional named `netune` TLS/HTTP2 connector profile. `None` uses stock `rustls`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tls_profile: Option<String>,
    /// Optional named `netune` HTTP/1.1 wire header/casing profile. `None` uses stock `netune`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub h1_profile: Option<String>,
}

impl TransportProfile {
    pub const STANDARD: Self = Self {
        http_version: HttpVersion::Auto,
        tls_profile: None,
        h1_profile: None,
    };

    #[must_use]
    pub fn is_standard(&self) -> bool {
        self.http_version == HttpVersion::Auto
            && self.tls_profile.is_none()
            && self.h1_profile.is_none()
    }

    pub fn validate(&self) -> Result<(), String> {
        for (field, value) in [
            ("transport.tls_profile", &self.tls_profile),
            ("transport.h1_profile", &self.h1_profile),
        ] {
            if let Some(name) = value {
                let trimmed = name.trim();
                if trimmed.is_empty() || trimmed.len() > 64 || trimmed.contains(char::is_whitespace)
                {
                    return Err(format!("invalid {field} '{name}'"));
                }
            }
        }
        Ok(())
    }
}

/// Declarative transport profile pair for a provider surface (default/streaming
/// lane plus an optional unary/control-plane override).
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProviderTransportSpec {
    /// Default transport profile used for inference / streaming requests.
    #[serde(flatten)]
    pub default: TransportProfile,
    /// Optional override for non-streaming / control-plane (unary) requests.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unary: Option<TransportProfile>,
}

impl ProviderTransportSpec {
    pub const STANDARD: Self = Self {
        default: TransportProfile::STANDARD,
        unary: None,
    };

    #[must_use]
    pub fn for_stream(&self) -> &TransportProfile {
        &self.default
    }

    #[must_use]
    pub fn for_unary(&self) -> &TransportProfile {
        self.unary.as_ref().unwrap_or(&self.default)
    }

    #[must_use]
    pub fn is_standard(&self) -> bool {
        self.default.is_standard()
            && self
                .unary
                .as_ref()
                .is_none_or(TransportProfile::is_standard)
    }

    pub fn validate(&self) -> Result<(), String> {
        self.default.validate()?;
        if let Some(ref unary) = self.unary {
            unary.validate()?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ApiRoot(String);

impl ApiRoot {
    pub fn parse(value: &str) -> Result<Self, String> {
        let url = url::Url::parse(value).map_err(|e| format!("invalid API root: {e}"))?;
        if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
            return Err("API root must be an absolute HTTP(S) URL".into());
        }
        if !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err("API root must not contain credentials, a query, or a fragment".into());
        }
        Ok(Self(url.as_str().trim_end_matches('/').to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Append a protocol-defined relative path without stripping or replacing root segments.
    pub fn append(&self, path: &str) -> String {
        format!("{}/{}", self.0, path)
    }
}

impl TryFrom<String> for ApiRoot {
    type Error = String;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::parse(&value)
    }
}
impl From<ApiRoot> for String {
    fn from(value: ApiRoot) -> Self {
        value.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CatalogShape {
    #[serde(rename = "openai")]
    OpenAi,
    Anthropic,
    Google,
}
impl CatalogShape {
    pub fn from_wire_protocol(protocol: nuo_inference_wire::WireProtocol) -> Self {
        match protocol {
            nuo_inference_wire::WireProtocol::AnthropicMessages => Self::Anthropic,
            nuo_inference_wire::WireProtocol::GoogleGenerateContent
            | nuo_inference_wire::WireProtocol::GoogleInteractions => Self::Google,
            nuo_inference_wire::WireProtocol::OpenAiChatCompletions
            | nuo_inference_wire::WireProtocol::OpenAiResponses => Self::OpenAi,
        }
    }

    /// The catalog path, relative to the provider's API root.
    ///
    /// The endpoint is `root_url + path`. The path is a property of the
    /// *shape*, so a new provider reusing an existing shape inherits it with no
    /// new code.
    pub fn path(self) -> &'static str {
        "models"
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteCatalogSource {
    Endpoint(CatalogShape),
    /// Built-in provider-owned custom catalog discovery, keyed by an opaque
    /// surface id (e.g. `"deepseek"`).
    Custom(&'static str),
    /// Sandboxed WASM Provider Plugin catalog discovery (`fetch_catalog` hook),
    /// keyed by the plugin's stable id.
    Plugin(String),
    None,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(tag = "source", content = "format", rename_all = "kebab-case")]
enum WireRemoteCatalogSource {
    Endpoint(CatalogShape),
    Plugin(String),
    None,
}

impl serde::Serialize for RemoteCatalogSource {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Endpoint(shape) => {
                WireRemoteCatalogSource::Endpoint(*shape).serialize(serializer)
            }
            Self::Plugin(id) => WireRemoteCatalogSource::Plugin(id.clone()).serialize(serializer),
            Self::Custom(_) | Self::None => WireRemoteCatalogSource::None.serialize(serializer),
        }
    }
}

impl<'de> serde::Deserialize<'de> for RemoteCatalogSource {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match WireRemoteCatalogSource::deserialize(deserializer)? {
            WireRemoteCatalogSource::Endpoint(shape) => Ok(Self::Endpoint(shape)),
            WireRemoteCatalogSource::Plugin(id) => Ok(Self::Plugin(id)),
            WireRemoteCatalogSource::None => Ok(Self::None),
        }
    }
}

/// Declarative cache capabilities, with exact model exceptions over a default.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProviderPromptCache {
    pub default: Option<crate::cache::PromptCacheCapabilities>,
    pub models: std::collections::BTreeMap<String, crate::cache::PromptCacheCapabilities>,
}
impl ProviderPromptCache {
    pub fn resolve(&self, model: &str) -> crate::cache::PromptCacheCapabilities {
        self.models
            .get(model)
            .or(self.default.as_ref())
            .cloned()
            .unwrap_or_else(crate::cache::PromptCacheCapabilities::unsupported)
    }
    pub fn validate(&self) -> Result<(), String> {
        for capabilities in self.default.iter().chain(self.models.values()) {
            capabilities.validate().map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

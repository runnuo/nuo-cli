//! Declarative Role Plugin schemas.
//!
//! A Role Plugin package (`$XDG_CONFIG_HOME/nuo/roles/<id>/role.toml`) declares
//! exactly three concerns:
//!
//! 1. **Self-identity prompt** (`instructions` or `prompt_file`);
//! 2. **Tools** (`tools.builtin`, `tools.admit_mcp`, `tools.wasm`);
//! 3. **Permission requirements** (`permissions`).
//!
//! These are pure data schemas — discovery, digest computation, and WASM
//! execution live in `nuo-persistence` and `nuo-plugin-wasm`.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::AgentIdentity;
use nuo_tool::RiskProfile;

/// Current `role.toml` manifest schema version.
pub const ROLE_PLUGIN_SCHEMA_VERSION: u32 = 1;

/// Reserved `DynamicToolSink` source key for active Role Plugin WASM tools.
pub const ROLE_PLUGIN_TOOL_SOURCE: &str = "role-plugin";

/// Default wall-clock budget for a single WASM tool invocation (30 s).
pub const DEFAULT_WASM_TIMEOUT_MS: u64 = 30_000;

/// Hard upper ceiling for a single WASM tool invocation timeout (120 s).
pub const MAX_WASM_TIMEOUT_MS: u64 = 120_000;

/// Default linear memory ceiling per WASM tool invocation (16 MiB).
pub const DEFAULT_WASM_MAX_MEMORY_BYTES: usize = 16 * 1024 * 1024;

/// Hard upper ceiling for linear memory per WASM tool invocation (64 MiB).
pub const MAX_WASM_MEMORY_BYTES: usize = 64 * 1024 * 1024;

/// Default deterministic instruction fuel budget per WASM tool invocation.
pub const DEFAULT_WASM_MAX_FUEL: u64 = 10_000_000;

/// Hard upper ceiling for deterministic instruction fuel per WASM tool invocation.
pub const MAX_WASM_FUEL: u64 = 1_000_000_000;

/// Hard upper ceiling on the number of WASM tools a single Role Plugin may declare.
pub const MAX_WASM_TOOLS_PER_ROLE: usize = 32;

/// Validate whether a role or tool identifier is strict kebab-case:
/// lowercase ASCII letters, digits, and single internal hyphens.
#[must_use]
pub fn is_valid_role_id(id: &str) -> bool {
    !id.is_empty()
        && !id.starts_with('-')
        && !id.ends_with('-')
        && !id.contains("--")
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// Validate whether a WASM tool name is a clean snake_case identifier.
#[must_use]
pub fn is_valid_tool_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('_')
        && !name.ends_with('_')
        && !name.starts_with("mcp__")
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// Validate that a relative asset path inside a role plugin cannot escape
/// its package directory (`..`, absolute paths, null bytes, backslashes).
pub fn validate_relative_asset_path(raw: &str) -> Result<(), String> {
    if raw.is_empty() || raw.contains('\0') || raw.contains('\\') {
        return Err(format!("invalid plugin asset path '{raw}'"));
    }
    let path = std::path::Path::new(raw);
    if path.is_absolute() {
        return Err(format!("plugin asset path '{raw}' must be relative"));
    }
    for component in path.components() {
        match component {
            std::path::Component::Normal(_) | std::path::Component::CurDir => {}
            _ => {
                return Err(format!(
                    "plugin asset path '{raw}' must not traverse outside the plugin directory"
                ));
            }
        }
    }
    Ok(())
}

/// Declarative Role Plugin manifest (`role.toml`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RolePluginManifest {
    /// Manifest format version (must be [`ROLE_PLUGIN_SCHEMA_VERSION`]).
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    /// Stable kebab-case role identifier (must match the plugin directory name).
    pub id: String,
    /// Human-readable display name.
    pub name: String,
    /// Optional semantic version string.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Short summary shown in `/role` listings and confirmations.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Inline self-identity prompt (mutually exclusive with `prompt_file`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
    /// Relative path to a Markdown/text prompt file inside the plugin directory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_file: Option<String>,
    /// Whether this role binds to a project workspace (`true`, default) or runs
    /// workspace-free across directories (`false`, e.g. `philosophist`, `ops`).
    #[serde(default = "default_workspace_bound")]
    pub workspace_bound: bool,
    /// Admitted built-in tools, MCP servers, and bundled WASM tools.
    #[serde(default)]
    pub tools: RoleToolsSpec,
    /// Declared permission posture and host capability requirements.
    #[serde(default)]
    pub permissions: RolePermissions,
}

fn default_schema_version() -> u32 {
    ROLE_PLUGIN_SCHEMA_VERSION
}

const fn default_workspace_bound() -> bool {
    true
}

impl Default for RolePluginManifest {
    fn default() -> Self {
        Self {
            schema_version: ROLE_PLUGIN_SCHEMA_VERSION,
            id: String::new(),
            name: String::new(),
            version: None,
            description: None,
            instructions: None,
            prompt_file: None,
            workspace_bound: true,
            tools: RoleToolsSpec::default(),
            permissions: RolePermissions::default(),
        }
    }
}

impl RolePluginManifest {
    /// Validate structural invariants of the manifest against its directory `dir_id`.
    pub fn validate(&mut self, dir_id: &str) -> Result<(), String> {
        if self.schema_version != ROLE_PLUGIN_SCHEMA_VERSION {
            return Err(format!(
                "unsupported schema_version {} (expected {})",
                self.schema_version, ROLE_PLUGIN_SCHEMA_VERSION
            ));
        }
        if self.id.trim().is_empty() {
            self.id = dir_id.to_string();
        }
        if !is_valid_role_id(&self.id) {
            return Err(format!(
                "invalid role id '{}': must be strict kebab-case",
                self.id
            ));
        }
        if self.id != dir_id {
            return Err(format!(
                "manifest id '{}' does not match plugin directory '{}'",
                self.id, dir_id
            ));
        }
        if crate::MainAgentRole::parse(&self.id).is_some()
            || matches!(self.id.as_str(), "approve" | "revoke" | "list" | "inspect")
        {
            return Err(format!(
                "role id '{}' is reserved by a built-in role or /role subcommand",
                self.id
            ));
        }
        if self.name.trim().is_empty() {
            self.name = self.id.clone();
        }
        if self
            .instructions
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
            && self
                .prompt_file
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty())
        {
            return Err("declare either `instructions` or `prompt_file`, not both".to_string());
        }
        if let Some(prompt_file) = self.prompt_file.as_deref() {
            validate_relative_asset_path(prompt_file)?;
        }
        if self.tools.wasm.len() > MAX_WASM_TOOLS_PER_ROLE {
            return Err(format!(
                "role plugin declares {} wasm tools (max {MAX_WASM_TOOLS_PER_ROLE})",
                self.tools.wasm.len()
            ));
        }
        let mut seen_tools = std::collections::HashSet::new();
        for tool in &self.tools.wasm {
            tool.validate()?;
            if !seen_tools.insert(tool.name.as_str()) {
                return Err(format!("duplicate wasm tool name '{}'", tool.name));
            }
        }
        self.permissions.validate()?;
        Ok(())
    }

    /// Whether activating this role plugin requires explicit user Admission
    /// against its content digest (`[INV-ROLEPLUG-04]`).
    #[must_use]
    pub fn requires_admission(&self) -> bool {
        !self.tools.wasm.is_empty() || self.permissions.requires_admission()
    }

    /// Build the [`AgentIdentity`] from resolved prompt text or name/description.
    #[must_use]
    pub fn identity_with_instructions(&self, resolved_instructions: Option<&str>) -> AgentIdentity {
        if let Some(inst) = resolved_instructions.filter(|s| !s.trim().is_empty()) {
            AgentIdentity::from_directive(inst.to_string())
        } else if let Some(desc) = self.description.as_deref().filter(|s| !s.trim().is_empty()) {
            AgentIdentity::new(self.name.clone(), desc.to_string())
        } else {
            AgentIdentity::new(self.name.clone(), "")
        }
    }
}

/// Tool declarations inside a Role Plugin manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RoleToolsSpec {
    /// Built-in tool allowlist patterns (`"*"`, exact name, or `"prefix*"`).
    #[serde(default = "default_builtin_tools")]
    pub builtin: Vec<String>,
    /// Admitted MCP server patterns (default: none).
    #[serde(default)]
    pub admit_mcp: Vec<String>,
    /// Bundled Core WASM tool definitions.
    #[serde(default)]
    pub wasm: Vec<WasmToolSpec>,
}

fn default_builtin_tools() -> Vec<String> {
    vec!["*".to_string()]
}

impl Default for RoleToolsSpec {
    fn default() -> Self {
        Self {
            builtin: default_builtin_tools(),
            admit_mcp: Vec::new(),
            wasm: Vec::new(),
        }
    }
}

/// Declaration of one Core WASM tool bundled inside a Role Plugin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WasmToolSpec {
    /// Unique tool name exposed to the model (snake_case, cannot collide with built-ins).
    pub name: String,
    /// Relative path to the `.wasm` binary inside the plugin directory.
    pub module: String,
    /// Natural-language description surfaced to the model.
    pub description: String,
    /// JSON Schema for the tool's input arguments.
    #[serde(default = "default_parameters_schema")]
    pub parameters_schema: serde_json::Value,
    /// Declared capability risk profile (evaluated by `nuo-security`).
    #[serde(default)]
    pub risk_profile: WasmToolRisk,
    /// Per-call wall-clock timeout in milliseconds.
    #[serde(default = "default_timeout_ms")]
    pub timeout_ms: u64,
    /// Maximum linear memory in bytes.
    #[serde(default = "default_max_memory_bytes")]
    pub max_memory_bytes: usize,
    /// Maximum instruction fuel per invocation.
    #[serde(default = "default_max_fuel")]
    pub max_fuel: u64,
}

fn default_parameters_schema() -> serde_json::Value {
    serde_json::json!({
        "type": "object",
        "properties": {},
        "additionalProperties": false
    })
}

fn default_timeout_ms() -> u64 {
    DEFAULT_WASM_TIMEOUT_MS
}

fn default_max_memory_bytes() -> usize {
    DEFAULT_WASM_MAX_MEMORY_BYTES
}

fn default_max_fuel() -> u64 {
    DEFAULT_WASM_MAX_FUEL
}

impl WasmToolSpec {
    pub fn validate(&self) -> Result<(), String> {
        if !is_valid_tool_name(&self.name) {
            return Err(format!(
                "invalid wasm tool name '{}': must be snake_case and not start with 'mcp__'",
                self.name
            ));
        }
        if nuo_tool::BuiltinTool::from_name(&self.name).is_some() {
            return Err(format!(
                "wasm tool '{}' cannot shadow built-in tool",
                self.name
            ));
        }
        validate_relative_asset_path(&self.module)?;
        if !self.module.ends_with(".wasm") {
            return Err(format!(
                "wasm tool '{}' module '{}' must end with '.wasm'",
                self.name, self.module
            ));
        }
        if self.description.trim().is_empty() {
            return Err(format!("wasm tool '{}' must have a description", self.name));
        }
        if !self.parameters_schema.is_object() {
            return Err(format!(
                "wasm tool '{}' parameters_schema must be a JSON object",
                self.name
            ));
        }
        if self.timeout_ms == 0 || self.timeout_ms > MAX_WASM_TIMEOUT_MS {
            return Err(format!(
                "wasm tool '{}' timeout_ms must be in 1..={MAX_WASM_TIMEOUT_MS}",
                self.name
            ));
        }
        if self.max_memory_bytes < 65_536 || self.max_memory_bytes > MAX_WASM_MEMORY_BYTES {
            return Err(format!(
                "wasm tool '{}' max_memory_bytes must be in 65536..={MAX_WASM_MEMORY_BYTES}",
                self.name
            ));
        }
        if self.max_fuel == 0 || self.max_fuel > MAX_WASM_FUEL {
            return Err(format!(
                "wasm tool '{}' max_fuel must be in 1..={MAX_WASM_FUEL}",
                self.name
            ));
        }
        Ok(())
    }

    /// Compute the effective [`RiskProfile`] for this WASM tool, enforcing a
    /// host-derived floor from the role's admitted [`RolePermissions`].
    ///
    /// A manifest cannot downgrade a tool's risk below the capabilities it can
    /// actually invoke: `fs_write` implies at least `Destructive`, and any
    /// `allow_domains` entry implies at least `NetworkAccess`.
    #[must_use]
    pub fn effective_risk_profile(&self, permissions: &RolePermissions) -> RiskProfile {
        let declared = self.risk_profile.to_risk_profile();
        let floor = if permissions.fs_write {
            RiskProfile::Destructive
        } else if !permissions.allow_domains.is_empty() {
            RiskProfile::NetworkAccess
        } else {
            RiskProfile::ReadOnly
        };
        if risk_severity(declared) >= risk_severity(floor) {
            declared
        } else {
            floor
        }
    }
}

fn risk_severity(profile: RiskProfile) -> u8 {
    match profile {
        RiskProfile::ReadOnly => 0,
        RiskProfile::IdempotentMutation => 1,
        RiskProfile::NetworkAccess => 2,
        RiskProfile::Destructive => 3,
        RiskProfile::ArbitraryExecution => 4,
    }
}

/// Serializable mirror of [`nuo_tool::RiskProfile`] for `role.toml`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WasmToolRisk {
    #[default]
    ReadOnly,
    IdempotentMutation,
    NetworkAccess,
    Destructive,
    ArbitraryExecution,
}

impl WasmToolRisk {
    #[must_use]
    pub fn to_risk_profile(self) -> RiskProfile {
        match self {
            Self::ReadOnly => RiskProfile::ReadOnly,
            Self::IdempotentMutation => RiskProfile::IdempotentMutation,
            Self::NetworkAccess => RiskProfile::NetworkAccess,
            Self::Destructive => RiskProfile::Destructive,
            Self::ArbitraryExecution => RiskProfile::ArbitraryExecution,
        }
    }
}

/// Permission posture and host capability requirements declared by a Role Plugin.
///
/// Plugins declare restrictions and requested capabilities; the host security
/// chain enforces them (`[INV-SEC-24]`, `[INV-ROLEPLUG-02]`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RolePermissions {
    /// Default workspace confinement posture (default: `true`).
    #[serde(default = "default_true")]
    pub confined: bool,
    /// Hard-deny tool rules enforced synchronously by `nuo-security`.
    /// Format: `"tool_name"` (scope `"*"`) or `"tool_name:scope_pattern"`.
    #[serde(default)]
    pub deny: Vec<String>,
    /// Allowlisted HTTP egress domains for WASM tools (`"api.example.com"` or `"*.example.com"`).
    #[serde(default)]
    pub allow_domains: Vec<String>,
    /// Whether WASM tools may read workspace-contained files.
    #[serde(default)]
    pub fs_read: bool,
    /// Whether WASM tools may write workspace-contained files.
    #[serde(default)]
    pub fs_write: bool,
    /// Explicitly allowlisted environment variable names for WASM tools.
    #[serde(default)]
    pub env_vars: Vec<String>,
}

fn default_true() -> bool {
    true
}

impl Default for RolePermissions {
    fn default() -> Self {
        Self {
            confined: true,
            deny: Vec::new(),
            allow_domains: Vec::new(),
            fs_read: false,
            fs_write: false,
            env_vars: Vec::new(),
        }
    }
}

impl RolePermissions {
    /// Validate permission declarations.
    pub fn validate(&self) -> Result<(), String> {
        for domain in &self.allow_domains {
            let trimmed = domain.trim();
            if !is_valid_allow_domain(trimmed) {
                return Err(format!(
                    "invalid allow_domains entry '{domain}': specify an exact host (e.g. 'api.example.com') or subdomain wildcard ('*.example.com')"
                ));
            }
        }
        for var in &self.env_vars {
            if var.trim().is_empty() || var.contains('=') || var.contains('\0') {
                return Err(format!("invalid env_vars entry '{var}'"));
            }
        }
        Ok(())
    }

    /// Whether any elevated host capability is requested, requiring Admission.
    #[must_use]
    pub fn requires_admission(&self) -> bool {
        !self.confined
            || self.fs_read
            || self.fs_write
            || !self.allow_domains.is_empty()
            || !self.env_vars.is_empty()
    }

    /// Parse `deny` strings into `(tool, scope)` pairs for `PermissionRuleConfig`.
    #[must_use]
    pub fn parsed_deny_rules(&self) -> Vec<(String, String)> {
        self.deny
            .iter()
            .filter_map(|raw| {
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    return None;
                }
                if let Some((tool, scope)) = trimmed.split_once(':') {
                    let tool = tool.trim();
                    let scope = scope.trim();
                    if tool.is_empty() {
                        None
                    } else {
                        Some((
                            tool.to_string(),
                            if scope.is_empty() {
                                "*".to_string()
                            } else {
                                scope.to_string()
                            },
                        ))
                    }
                } else {
                    Some((trimmed.to_string(), "*".to_string()))
                }
            })
            .collect()
    }

    /// Check whether `host` (lowercase hostname without port) is allowed by `allow_domains`.
    #[must_use]
    pub fn admits_domain(&self, host: &str) -> bool {
        let host = host.trim().to_ascii_lowercase();
        if host.is_empty() {
            return false;
        }
        self.allow_domains.iter().any(|pattern| {
            let pat = pattern.trim().to_ascii_lowercase();
            if let Some(suffix) = pat.strip_prefix("*.") {
                host.ends_with(&format!(".{suffix}")) && host.len() > suffix.len() + 1
            } else {
                host == pat
            }
        })
    }
}

fn is_valid_allow_domain(trimmed: &str) -> bool {
    if trimmed.is_empty()
        || trimmed.chars().any(char::is_whitespace)
        || trimmed.contains(['/', '\\', '?', '#', '@'])
    {
        return false;
    }
    // Allow IPv6 loopback literal `::1` explicitly, reject `host:port` elsewhere.
    if trimmed == "::1" {
        return true;
    }
    if trimmed.contains(':') {
        return false;
    }
    if let Some(suffix) = trimmed.strip_prefix("*.") {
        // Require at least two labels after `*.` (ban `*.`, `*.*`, `*.com`).
        return !suffix.is_empty()
            && !suffix.contains('*')
            && !suffix.starts_with('.')
            && !suffix.ends_with('.')
            && !suffix.contains("..")
            && suffix.contains('.');
    }
    !trimmed.contains('*')
        && !trimmed.starts_with('.')
        && !trimmed.ends_with('.')
        && !trimmed.contains("..")
}

/// A validated, disk-loaded Role Plugin package with its resolved prompt,
/// deterministic SHA-256 digest, and the exact `.wasm` module bytes that were
/// hashed (eliminating TOCTOU between Admission verification and compilation).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedRolePlugin {
    pub manifest: RolePluginManifest,
    pub resolved_instructions: Option<String>,
    pub root_dir: PathBuf,
    pub content_digest: String,
    /// Exact `.wasm` module bytes keyed by manifest relative path (`spec.module`).
    pub wasm_modules: BTreeMap<String, Arc<[u8]>>,
}

impl ResolvedRolePlugin {
    /// Materialize the [`AgentIdentity`] for this plugin.
    #[must_use]
    pub fn identity(&self) -> AgentIdentity {
        self.manifest
            .identity_with_instructions(self.resolved_instructions.as_deref())
    }

    /// Whether this plugin requires Admission approval before activating WASM tools
    /// or elevated host capabilities.
    #[must_use]
    pub fn requires_admission(&self) -> bool {
        self.manifest.requires_admission()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_minimal_and_wasm_manifest() {
        let mut manifest: RolePluginManifest = toml::from_str(
            r#"
schema_version = 1
id = "sec-auditor"
name = "Security Auditor"
description = "Audits code for vulnerabilities"
instructions = "You are a strict security auditor."

[tools]
builtin = ["read", "search_text"]
admit_mcp = []

[[tools.wasm]]
name = "cve_lookup"
module = "tools/cve_lookup.wasm"
description = "Look up CVE records"
risk_profile = "network_access"

[permissions]
confined = true
deny = ["execute_command", "write_file"]
allow_domains = ["services.nvd.nist.gov", "*.osv.dev"]
"#,
        )
        .expect("parse role.toml");

        manifest.validate("sec-auditor").expect("valid manifest");
        assert!(manifest.requires_admission());
        assert!(manifest.permissions.admits_domain("services.nvd.nist.gov"));
        assert!(manifest.permissions.admits_domain("api.osv.dev"));
        assert!(!manifest.permissions.admits_domain("osv.dev"));
        assert!(!manifest.permissions.admits_domain("evil.com"));
        assert_eq!(
            manifest.permissions.parsed_deny_rules(),
            vec![
                ("execute_command".to_string(), "*".to_string()),
                ("write_file".to_string(), "*".to_string()),
            ]
        );
    }

    #[test]
    fn refuses_builtin_shadowing_and_path_traversal() {
        let mut reserved = RolePluginManifest {
            id: "developer".into(),
            ..Default::default()
        };
        assert!(reserved.validate("developer").is_err());

        // Decoupled domain roles are regular plugins and must validate cleanly.
        for domain_id in ["philosophist", "ops"] {
            let mut domain = RolePluginManifest {
                id: domain_id.into(),
                workspace_bound: false,
                ..Default::default()
            };
            assert!(
                domain.validate(domain_id).is_ok(),
                "{domain_id} should be allowed as an external role plugin"
            );
        }
        assert!(RolePluginManifest::default().workspace_bound);

        let mut traversal = RolePluginManifest {
            id: "bad-plugin".into(),
            prompt_file: Some("../secret.md".into()),
            ..Default::default()
        };
        assert!(traversal.validate("bad-plugin").is_err());

        let mut shadowed_tool = RolePluginManifest {
            id: "bad-tool".into(),
            tools: RoleToolsSpec {
                wasm: vec![WasmToolSpec {
                    name: "read".into(),
                    module: "tools/read.wasm".into(),
                    description: "shadow read".into(),
                    parameters_schema: default_parameters_schema(),
                    risk_profile: WasmToolRisk::ReadOnly,
                    timeout_ms: DEFAULT_WASM_TIMEOUT_MS,
                    max_memory_bytes: DEFAULT_WASM_MAX_MEMORY_BYTES,
                    max_fuel: DEFAULT_WASM_MAX_FUEL,
                }],
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(shadowed_tool.validate("bad-tool").is_err());
    }

    #[test]
    fn rejects_wildcard_domain_allowlist() {
        for bad in [
            "*",
            "*.",
            "*.*",
            "*.com",
            "api.*.example.com",
            "api.example.com:8080",
            "https://api.example.com",
            "user@api.example.com",
            "api.example.com/path",
            ".example.com",
            "example..com",
        ] {
            let perms = RolePermissions {
                allow_domains: vec![bad.into()],
                ..Default::default()
            };
            assert!(
                perms.validate().is_err(),
                "expected allow_domains entry '{bad}' to be rejected"
            );
        }

        for good in [
            "api.example.com",
            "*.example.com",
            "localhost",
            "127.0.0.1",
            "::1",
        ] {
            let perms = RolePermissions {
                allow_domains: vec![good.into()],
                ..Default::default()
            };
            assert!(
                perms.validate().is_ok(),
                "expected allow_domains entry '{good}' to be accepted"
            );
        }
    }

    #[test]
    fn enforces_wasm_resource_ceilings_and_capability_risk_floor() {
        let base = WasmToolSpec {
            name: "audit_tool".into(),
            module: "tools/audit.wasm".into(),
            description: "Audit".into(),
            parameters_schema: default_parameters_schema(),
            risk_profile: WasmToolRisk::ReadOnly,
            timeout_ms: DEFAULT_WASM_TIMEOUT_MS,
            max_memory_bytes: DEFAULT_WASM_MAX_MEMORY_BYTES,
            max_fuel: DEFAULT_WASM_MAX_FUEL,
        };
        assert!(base.validate().is_ok());

        let mut too_slow = base.clone();
        too_slow.timeout_ms = MAX_WASM_TIMEOUT_MS + 1;
        assert!(too_slow.validate().is_err());

        let mut too_big = base.clone();
        too_big.max_memory_bytes = MAX_WASM_MEMORY_BYTES + 1;
        assert!(too_big.validate().is_err());

        let mut too_much_fuel = base.clone();
        too_much_fuel.max_fuel = MAX_WASM_FUEL + 1;
        assert!(too_much_fuel.validate().is_err());

        // Capability-derived risk floor prevents self-reported read_only downgrade.
        assert_eq!(
            base.effective_risk_profile(&RolePermissions::default()),
            RiskProfile::ReadOnly
        );
        assert_eq!(
            base.effective_risk_profile(&RolePermissions {
                allow_domains: vec!["api.example.com".into()],
                ..Default::default()
            }),
            RiskProfile::NetworkAccess
        );
        assert_eq!(
            base.effective_risk_profile(&RolePermissions {
                fs_write: true,
                ..Default::default()
            }),
            RiskProfile::Destructive
        );

        let mut exec_tool = base;
        exec_tool.risk_profile = WasmToolRisk::ArbitraryExecution;
        assert_eq!(
            exec_tool.effective_risk_profile(&RolePermissions {
                fs_write: true,
                ..Default::default()
            }),
            RiskProfile::ArbitraryExecution
        );
    }
}

//! Host-owned transcript headers. A descriptor describes a pending call and
//! the persisted result describes the finished call. No client code is selected
//! by a tool identifier.
pub mod diff;
pub mod shell_output;
mod streaming;

pub use diff::{DiffCache, DiffFrag, DiffHunk, DiffOp};
pub use streaming::parse_streaming_arguments;

use graticule_canvas::Color;
use nuo_ui_primitives::components::inline_layout::SemanticLine;
use nuo_ui_view::{ToolDisplaySpec, UiNode, UiView, sanitize_single_line};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::Arc;

use super::Theme;
use crate::model::document::ToolStepStatus;

/// Check the entire tree before interpreting its nodes or exposing intents.
/// Validate bounds before recursively examining every tab and section.
pub(crate) fn supported_view(view: &UiView) -> bool {
    fn supported(node: &UiNode) -> bool {
        match node {
            UiNode::Unknown => false,
            UiNode::Stack { children, .. } | UiNode::Section { children, .. } => {
                children.iter().all(supported)
            }
            UiNode::Tabs { tabs, .. } => tabs.iter().all(|tab| supported(&tab.content)),
            _ => true,
        }
    }
    view.version == nuo_ui_view::UI_VIEW_SCHEMA_VERSION && view.is_valid() && supported(&view.root)
}

/// An immutable snapshot owned by one thread. Rows retain their original
/// descriptors across thread switches and background snapshot deliveries.
#[derive(Clone, Debug, Default)]
pub struct ToolDisplayCatalog(Arc<BTreeMap<String, ToolDisplaySpec>>);

impl From<BTreeMap<String, ToolDisplaySpec>> for ToolDisplayCatalog {
    fn from(specs: BTreeMap<String, ToolDisplaySpec>) -> Self {
        Self(Arc::new(specs))
    }
}

impl ToolDisplayCatalog {
    pub fn get(&self, name: &str) -> Option<&ToolDisplaySpec> {
        self.0
            .get(name)
            .or_else(|| name.split_once(':').and_then(|(_, base)| self.0.get(base)))
    }
}

/// Resolved run state of a tool step. The model-side source of truth is
/// [`ToolStepStatus`]; this is its presentation classification. Kept separate
/// so the model does not depend on the render layer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ToolStatus {
    /// Ingesting streaming arguments from model provider (pre-dispatch).
    Ingesting,
    /// Arguments complete, actively executing in local host runtime / sandbox.
    Executing,
    /// Output present and not an error.
    Ok,
    /// Output present and the call failed. Failure is determined by the
    /// structured [`ToolStepStatus`] (set from `ToolOutput::is_error()` in
    /// `document.rs`), not by string-sniffing the output text — subagent
    /// failures carry an explicit `failed` flag and tool errors use
    /// `ToolOutput::Error`.
    Failed,
    /// The user explicitly denied permission for this call.
    Denied,
    /// The call was aborted before producing a result (e.g. user interrupt).
    Cancelled,
    /// The user interrupted the turn while the call was in flight, but the
    /// call drained and its partial result was preserved (an interrupted
    /// subagent). More alive than `Cancelled`: there is recovered work to
    /// inspect and possibly resume.
    Interrupted,
}

impl ToolStatus {
    /// Classify a tool step from its stored lifecycle. This is the primary
    /// constructor now that the model carries an explicit status.
    pub fn from_status(status: ToolStepStatus) -> Self {
        match status {
            ToolStepStatus::Ingesting => ToolStatus::Ingesting,
            ToolStepStatus::Executing => ToolStatus::Executing,
            ToolStepStatus::Ok => ToolStatus::Ok,
            ToolStepStatus::Failed => ToolStatus::Failed,
            ToolStepStatus::Denied => ToolStatus::Denied,
            ToolStepStatus::Cancelled => ToolStatus::Cancelled,
            ToolStepStatus::Interrupted => ToolStatus::Interrupted,
        }
    }

    /// Theme color used for the status rail / step accent. Centralizes the
    /// status→color mapping that step headers, sticky pins, and subagent steps
    /// previously each duplicated.
    ///
    /// The two live states use [`Theme::running`], not `info` (
    /// `[INV-TUI-RUNNING-01]`, amended). `info` is the scheme's **structural**
    /// hue — turn headers, `round N`, links, the info severity band — so reusing
    /// it for liveness made a running step and the `› turn N` above it the same
    /// color, and "this row is working" became indistinguishable from "this is
    /// where the turn starts". `Ingesting` stays on the muted rung: the call has
    /// been *announced*, arguments are still streaming, and nothing is executing
    /// yet — there is no liveness to advertise.
    pub fn color(self, theme: &Theme) -> Color {
        match self {
            // Announced, not yet dispatched: calm, inert until arguments land.
            ToolStatus::Ingesting => theme.muted(),
            // Args complete, executing locally — the one live state.
            ToolStatus::Executing => theme.running(),
            ToolStatus::Ok => theme.ok(),
            ToolStatus::Failed => theme.err(),
            // Warn color distinguishes a user denial from a runtime failure.
            ToolStatus::Denied => theme.warn(),
            // Cancelled steps one rung dimmer: the call was aborted.
            ToolStatus::Cancelled => theme.dim(),
            // Interrupted carries the same user-intervention tone as Denied,
            // but on a brighter accent: unlike a dropped call, an interrupted
            // subagent preserved partial work worth noticing.
            ToolStatus::Interrupted => theme.warn(),
        }
    }
}

/// A terminal result has a meaningful invocation even after a restore that
/// supplied no arguments. Generic summaries retain the short argument label
/// when the result only adds an opaque count (e.g. "3 matches").
pub(crate) fn semantic_summary(
    name: &str,
    arguments: &str,
    spec: Option<&ToolDisplaySpec>,
    view: Option<&UiView>,
    workspace_root: Option<&std::path::Path>,
) -> SemanticLine<'static> {
    let view = view.filter(|v| v.version == nuo_ui_view::UI_VIEW_SCHEMA_VERSION);
    let summary = view
        .and_then(|v| v.summary.as_deref())
        .map(sanitize_single_line)
        .filter(|s| !s.is_empty());
    let args = parse_streaming_arguments(arguments);
    let generic = ToolDisplaySpec {
        primary_arg: [
            "path",
            "file_path",
            "command",
            "query",
            "url",
            "pattern",
            "name",
            "description",
        ]
        .iter()
        .find(|key| args.contains_key(**key))
        .map(|key| (*key).to_string()),
        ..Default::default()
    };
    let spec = spec.unwrap_or(&generic);
    let call = spec.format_summary(
        name,
        |key| {
            args.get(key).and_then(|v| match v {
                Value::String(s) => Some(s.clone()),
                Value::Number(n) => Some(n.to_string()),
                Value::Bool(b) => Some(b.to_string()),
                _ => None,
            })
        },
        workspace_root,
    );
    let lead = match view.map(|v| &v.root) {
        Some(UiNode::Terminal { command, .. }) if !command.trim().is_empty() => {
            sanitize_single_line(command.lines().next().unwrap_or_default())
        }
        Some(UiNode::Diff { .. }) if summary.is_some() => nuo_ui_view::prettify_tool_name(name),
        _ => call,
    };
    let mut lead = sanitize_single_line(&lead);
    if lead.is_empty() {
        lead = "Tool".into();
    }
    let detail = summary.filter(|s| s != &lead);
    let mut line = SemanticLine::new().push_flexible(lead);
    if let Some(detail) = detail {
        line = line.push_fixed(" — ").push_flexible(detail);
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn declared_display_is_scoped_and_namespaced() {
        let catalog = ToolDisplayCatalog::from(BTreeMap::from([
            (
                "read".into(),
                ToolDisplaySpec {
                    summary_template: Some("Inspect {path}".into()),
                    ..Default::default()
                },
            ),
            (
                "ns:read".into(),
                ToolDisplaySpec {
                    verb: Some("Fetch".into()),
                    ..Default::default()
                },
            ),
        ]));
        let label = |catalog: &ToolDisplayCatalog, name: &str| {
            semantic_summary(
                name,
                r#"{"path":"src/lib.rs"}"#,
                catalog.get(name),
                None,
                None,
            )
            .to_plain_text()
        };
        assert_eq!(label(&catalog, "read"), "Inspect src/lib.rs");
        assert_eq!(label(&catalog, "ns:read"), "Fetch");
        assert_eq!(label(&catalog, "another:read"), "Inspect src/lib.rs");
        assert_eq!(
            label(&ToolDisplayCatalog::default(), "read"),
            "read src/lib.rs"
        );
    }

    #[test]
    fn malformed_or_streamed_arguments_never_dump_raw_syntax() {
        assert_eq!(
            semantic_summary("", "not json", None, None, None).to_plain_text(),
            "Tool"
        );
        let line = semantic_summary("inspect", r#"{"path":"a\nb"#, None, None, None);
        assert_eq!(line.to_plain_text(), "inspect a b");
    }
}

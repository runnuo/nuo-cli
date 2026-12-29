//! Host-owned disclosure policy shared by live, restored and nested results.
use crate::model::document::ToolStepStatus;
use nuo_protocol::ToolOutput;
use nuo_ui_view::{ToolDisplaySpec, UI_VIEW_SCHEMA_VERSION, UiNode};

pub const THINKING_KEY: &str = "thinking";

pub trait DisclosureSource {
    fn disclosure_default(&self, component: &str) -> Option<bool>;
}

impl DisclosureSource for std::collections::HashMap<String, bool> {
    fn disclosure_default(&self, component: &str) -> Option<bool> {
        self.get(component).copied()
    }
}

impl<T: DisclosureSource + ?Sized> DisclosureSource for std::sync::Arc<T> {
    fn disclosure_default(&self, component: &str) -> Option<bool> {
        (**self).disclosure_default(component)
    }
}

pub fn reasoning_expanded(source: &impl DisclosureSource) -> bool {
    source.disclosure_default(THINKING_KEY).unwrap_or(false)
}

/// Local settings group by result semantics. A descriptor may suggest one of
/// these categories before the result is available.
#[derive(Debug, PartialEq, Eq)]
pub struct Component {
    pub id: &'static str,
    pub label: &'static str,
    pub description: &'static str,
}

pub static COMPONENTS: &[Component] = &[
    Component {
        id: "terminal",
        label: "Command Execution Logs",
        description: "Command output and terminal logs",
    },
    Component {
        id: "diff",
        label: "File Changes (Diffs)",
        description: "File changes and write previews",
    },
    Component {
        id: "code",
        label: "Source Code",
        description: "Source and numbered code blocks",
    },
    Component {
        id: "list",
        label: "Lists",
        description: "File listings, search results and checklists",
    },
    Component {
        id: "tree",
        label: "Trees",
        description: "Hierarchical results",
    },
    Component {
        id: "table",
        label: "Tables",
        description: "Tabular results",
    },
    Component {
        id: "image",
        label: "Images",
        description: "Embedded images and previews",
    },
    Component {
        id: "markdown",
        label: "Markdown",
        description: "Formatted articles and documents",
    },
    Component {
        id: "other",
        label: "Other Results",
        description: "Text, mixed views and results without a declared category",
    },
];

/// Ignore framing and metadata when identifying a wrapped code block or
/// article. A genuinely mixed view belongs to the generic group.
fn node_category(root: &UiNode) -> Option<&'static str> {
    match root {
        UiNode::Diff { .. } => Some("diff"),
        UiNode::Terminal { .. } => Some("terminal"),
        UiNode::Code { .. } => Some("code"),
        UiNode::List { .. } => Some("list"),
        UiNode::Tree { .. } => Some("tree"),
        UiNode::Table { .. } => Some("table"),
        UiNode::Image { .. } | UiNode::Canvas { .. } => Some("image"),
        UiNode::Markdown { .. } => Some("markdown"),
        UiNode::Stack { children, .. } | UiNode::Section { children, .. } => {
            let has_markdown = children
                .iter()
                .any(|n| matches!(n, UiNode::Markdown { .. }));
            let mut groups = children.iter().filter(|child| {
                !matches!(child, UiNode::List { items, .. }
                    if items.len() == 1 && matches!(items[0].intent, Some(nuo_ui_view::UiIntent::OpenUrl { .. }))
                    && has_markdown)
            }).filter_map(node_category);
            let first = groups.next()?;
            Some(if groups.all(|group| group == first) {
                first
            } else {
                "other"
            })
        }
        _ => None,
    }
}

/// The caller respects manual pins. Failures always surface and cancelled
/// work stays folded. For a healthy step, explicit client settings outrank
/// result hints, which replace descriptor hints on completion.
pub(crate) fn tool_step_expanded(
    source: &impl DisclosureSource,
    status: ToolStepStatus,
    spec: Option<&ToolDisplaySpec>,
    result: Option<&ToolOutput>,
) -> bool {
    match status {
        ToolStepStatus::Failed | ToolStepStatus::Denied => return true,
        ToolStepStatus::Cancelled | ToolStepStatus::Interrupted => return false,
        _ => {}
    }
    let (group, hint) = match result {
        Some(ToolOutput::View { view, .. }) if view.version == UI_VIEW_SCHEMA_VERSION => (
            node_category(&view.root).unwrap_or("other"),
            view.default_expanded,
        ),
        Some(ToolOutput::View { .. }) => ("other", false),
        Some(ToolOutput::Shell { .. }) => ("terminal", false),
        Some(ToolOutput::Subagent { .. }) => return false,
        _ => {
            let key = spec
                .and_then(|s| s.category.as_deref())
                .filter(|key| COMPONENTS.iter().any(|c| c.id == *key))
                .unwrap_or("other");
            (
                key,
                spec.is_some_and(|s| s.has_inline_body && s.default_expanded),
            )
        }
    };
    source
        .disclosure_default(group)
        .unwrap_or(hint || group == "diff")
}

#[cfg(test)]
mod tests {
    use super::*;
    use nuo_ui_view::UiView;
    use std::collections::HashMap;

    #[test]
    fn explicit_false_beats_result_hint_even_for_historical_views() {
        let result = ToolOutput::view(
            "",
            UiView::new(
                UiNode::column(
                    "root",
                    vec![
                        UiNode::text("meta", "metadata"),
                        UiNode::code("body", None, "", None),
                    ],
                ),
                "",
            )
            .with_default_expanded(true),
        );
        let expanded = |source: &HashMap<String, bool>, status| {
            tool_step_expanded(source, status, None, Some(&result))
        };
        assert!(expanded(&HashMap::new(), ToolStepStatus::Ok));
        let disabled = HashMap::from([("code".to_string(), false)]);
        assert!(!expanded(&disabled, ToolStepStatus::Ok));
        for status in [ToolStepStatus::Failed, ToolStepStatus::Denied] {
            assert!(expanded(&disabled, status));
        }
        for status in [ToolStepStatus::Cancelled, ToolStepStatus::Interrupted] {
            assert!(!expanded(&HashMap::new(), status));
        }
    }

    #[test]
    fn only_known_semantic_keys_are_taken_from_the_catalog() {
        let mut spec = ToolDisplaySpec {
            category: Some("thinking".into()),
            ..Default::default()
        };
        let cfg = HashMap::from([("thinking".into(), true), ("image".into(), true)]);
        assert!(!tool_step_expanded(
            &cfg,
            ToolStepStatus::Executing,
            Some(&spec),
            None
        ));
        spec.category = Some("image".into());
        assert!(tool_step_expanded(
            &cfg,
            ToolStepStatus::Executing,
            Some(&spec),
            None
        ));
        assert!(reasoning_expanded(&cfg));
    }
}

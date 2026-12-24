//! Step interaction decisions: classifying pointer hits on step summaries.
//!
//! The transcript layout marks step summaries with sentinel `block_idx` values
//! (`TOOL_STEP_BLOCK_IDX` / `REASONING_BLOCK_IDX`) so the click/hover
//! machinery can tell them apart from prose, code, and table cells. This
//! module owns those sentinels and the "what kind of step is under the
//! pointer" classification, so the app's event loop (`lib.rs`) speaks in terms
//! of [`StepKind`] instead of raw layout sentinels scattered across match
//! arms.
//!
//! It depends only on the layout layer — no render or app-state dependency —
//! keeping the interaction vocabulary free of layering cycles and unit-testable
//! in isolation.

use nuo_view::model::layout::{
    COMMAND_RESULT_BLOCK_IDX, COMPACTED_CARD_BLOCK_IDX, InteractiveTarget, NOTICE_BLOCK_IDX,
    REASONING_BLOCK_IDX, SemanticCursor, TOOL_STEP_BLOCK_IDX,
};
/// Which kind of step a pointer hit resolved to.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StepKind {
    /// A tool step or subagent task summary.
    ToolStep,
    /// A reasoning trace summary.
    Reasoning,
    /// An expandable notice / live provider-retry entry.
    Notice,
    /// A command invocation with its result body.
    CommandResult,
    /// An expandable compaction checkpoint card.
    CompactedCard,
}

impl StepKind {
    /// The keyboard-focus target this summary kind maps to.
    pub fn focus_target(self, mi: usize) -> InteractiveTarget {
        match self {
            StepKind::ToolStep => InteractiveTarget::tool_step(mi),
            StepKind::Reasoning => InteractiveTarget::reasoning(mi),
            StepKind::Notice => InteractiveTarget::notice(mi),
            StepKind::CommandResult => InteractiveTarget::command_result(mi),
            StepKind::CompactedCard => InteractiveTarget::compacted_card(mi),
        }
    }
}

/// Classify a resolved cursor as a hit on a step summary, returning its
/// message index and kind. Returns `None` for non-summary regions (prose,
/// code blocks, table cells, the input box, …).
///
/// Drives click routing — toggle / subagent navigation / the detail overlay —
/// and the hover affordance, so every call site shares one notion of "what
/// counts as a step summary".
///
/// Every sentinel a renderer records for an interactive entry must be listed
/// here: a missing arm silently downgrades the entry's click to a plain text
/// selection while it still renders a disclosure marker and an activation hint.
pub fn summary_at(cursor: &SemanticCursor) -> Option<(usize, StepKind)> {
    let kind = match cursor.block_idx {
        TOOL_STEP_BLOCK_IDX => StepKind::ToolStep,
        REASONING_BLOCK_IDX => StepKind::Reasoning,
        NOTICE_BLOCK_IDX => StepKind::Notice,
        COMMAND_RESULT_BLOCK_IDX => StepKind::CommandResult,
        COMPACTED_CARD_BLOCK_IDX => StepKind::CompactedCard,
        _ => return None,
    };
    Some((cursor.message_idx, kind))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cursor(block_idx: usize, mi: usize) -> SemanticCursor {
        SemanticCursor::new(mi, block_idx, 0)
    }

    #[test]
    fn tool_step_summary_classifies() {
        let (mi, kind) = summary_at(&cursor(TOOL_STEP_BLOCK_IDX, 7)).unwrap();
        assert_eq!(mi, 7);
        assert_eq!(kind, StepKind::ToolStep);
    }

    #[test]
    fn thinking_summary_classifies() {
        let (mi, kind) = summary_at(&cursor(REASONING_BLOCK_IDX, 3)).unwrap();
        assert_eq!(mi, 3);
        assert_eq!(kind, StepKind::Reasoning);
    }

    #[test]
    fn non_summary_is_none() {
        assert!(summary_at(&cursor(5, 0)).is_none());
        assert!(summary_at(&cursor(0, 0)).is_none());
    }

    /// A click on a marked entry must classify as that entry, and the focus
    /// target a click produces must match the one the same entry declares when
    /// focus walks the transcript — the pairing that makes "clicked it" and
    /// "focused it" the same component.
    #[test]
    fn every_marked_entry_classifies_and_focuses_identically() {
        use nuo_view::model::layout::InteractiveTarget;
        let cases = [
            (TOOL_STEP_BLOCK_IDX, StepKind::ToolStep),
            (REASONING_BLOCK_IDX, StepKind::Reasoning),
            (NOTICE_BLOCK_IDX, StepKind::Notice),
            (COMMAND_RESULT_BLOCK_IDX, StepKind::CommandResult),
            (COMPACTED_CARD_BLOCK_IDX, StepKind::CompactedCard),
        ];
        for (block_idx, expected_kind) in cases {
            let (mi, kind) = summary_at(&cursor(block_idx, 9))
                .unwrap_or_else(|| panic!("block sentinel {block_idx} must classify"));
            assert_eq!(mi, 9);
            assert_eq!(kind, expected_kind);
            assert_eq!(
                kind.focus_target(mi),
                InteractiveTarget::for_block(block_idx, mi)
                    .expect("classified entry must have a focus target"),
                "click and focus must agree for {expected_kind:?}"
            );
        }
    }

    /// A marked entry must never classify when the pointer is on prose — the
    /// inverse guard, so the classifier cannot claim ordinary text.
    #[test]
    fn prose_regions_never_classify_as_entries() {
        assert!(summary_at(&cursor(0, 4)).is_none());
        assert!(summary_at(&cursor(12, 4)).is_none());
    }
}

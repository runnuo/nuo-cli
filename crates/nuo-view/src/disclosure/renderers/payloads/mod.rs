//! TUI renderers for the declarative view contract and plain-text fallback.

pub(crate) mod code;
pub(crate) mod command;
pub(crate) mod diff;
pub(crate) mod summary;
pub(crate) mod ui_view;

#[cfg(test)]
mod tests;

pub(crate) use code::draw_code_content;
use command::draw_command_content;
pub(crate) use diff::draw_diff_content;
#[cfg(test)]
pub(crate) use diff::{project_frags_to_wrapped, project_syntax_diff_frags, project_syntax_slice};
#[cfg(test)]
pub(crate) use summary::semantic_tool_summary_line;
pub(crate) use summary::{
    draw_blank_rows, draw_semantic_step_summary, draw_step_summary, tool_summary_line,
};

#[cfg(test)]
pub(crate) use command::{
    coverage_footer, first_salient_signature, fold_signature_for_budget, termination_footer,
};

pub(crate) use ui_view::draw_tool_result;

/// Byte offsets for a composited tool body refer to the human-visible
/// strings, not to the model observation (which may have different content).
/// Line wrapping and gutters are deliberately excluded. Keep this per-frame
/// allocation bounded even when alignment adds padding to many short cells.
#[derive(Default)]
struct SelectableText {
    content: String,
    cursor: usize,
}

impl SelectableText {
    fn push(&mut self, text: &str) -> usize {
        let start = self.cursor;
        self.cursor = self.cursor.saturating_add(text.len()).saturating_add(1);
        if self.cursor <= 2 * nuo_ui_view::UI_VIEW_MAX_TEXT_BYTES {
            self.content.push_str(text);
            self.content.push('\n');
        }
        start
    }

    fn finish(mut self) -> String {
        self.content.pop();
        self.content
    }
}

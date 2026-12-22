//! Per-tool body content renderers (bash output, grep, find, diff, file write, code blocks).

pub(crate) mod code;
pub(crate) mod command;
pub(crate) mod diff;
pub(crate) mod image;
pub(crate) mod listing;
pub(crate) mod matches;
pub(crate) mod summary;
pub(crate) mod ui_view;
pub(crate) mod web;

#[cfg(test)]
mod tests;

pub(crate) use code::{draw_code_content, normalize_code_content};
pub(crate) use command::{draw_command_content, emit_command_lines};
pub(crate) use diff::{draw_diff_content, find_start_line_in_file};
#[cfg(test)]
pub(crate) use diff::{project_frags_to_wrapped, project_syntax_diff_frags, project_syntax_slice};
pub(crate) use image::draw_image_content;
pub(crate) use listing::draw_listing_content;
pub(crate) use matches::draw_matches_content;
#[cfg(test)]
pub(crate) use summary::semantic_tool_summary_line;
pub(crate) use summary::{
    draw_blank_rows, draw_semantic_step_summary, draw_step_summary, tool_summary_line,
};
pub(crate) use web::{draw_web_article_content, draw_web_search_content};

#[cfg(test)]
pub(crate) use command::{
    coverage_footer, first_salient_signature, fold_signature_for_budget, termination_footer,
};
#[cfg(test)]
pub(crate) use listing::{parse_listing_header, split_dir_leaf};
#[cfg(test)]
pub(crate) use matches::{is_matches_header, literal_query, segment_matches};

use crate::disclosure::renderers::base::RenderCtx;
use crate::model::selection::SelectionState;
use crate::text_layout::block_selection_range;
use crate::tools::{DiffCache, ResultKind};
use graticule_canvas::{Modifier, Style};

/// Render an explicit tool failure as error text on the shared code surface.
/// It deliberately has no line-number gutter: these rows describe the failed
/// operation and are not source-file content.
pub(crate) fn draw_tool_error(
    ctx: &mut RenderCtx<'_, '_>,
    mi: usize,
    block_idx: usize,
    output: &str,
    selection: &SelectionState,
    indent: usize,
    inner_w: usize,
) {
    let bg = ctx.theme.code_surface();
    let pad = Style::default().bg(bg);
    let error = Style::default()
        .bg(bg)
        .fg(ctx.theme.err())
        .add_modifier(Modifier::BOLD);
    let selection = block_selection_range(selection, mi, block_idx);
    let _ = emit_command_lines(
        ctx,
        mi,
        block_idx,
        indent,
        inner_w.max(1),
        pad,
        selection,
        output,
        error,
        0,
    );
}

/// Render an expanded tool step's content — no `Result`/`Diff` label, no
/// separator. The renderer is selected from the **structured result payload**
/// (`result_kind`), never from the tool's name: a typed `Shell` or declarative
/// `Terminal` view gets the command body, `Patch` a diff, `Code` a numbered
/// block, and so on. Anything unclassified falls back to [`draw_code_content`].
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_tool_result(
    ctx: &mut RenderCtx<'_, '_>,
    mi: usize,
    message_id: u64,
    arguments: &str,
    output: &str,
    structured: Option<&nuo_protocol::ToolOutput>,
    diff_cache: &mut DiffCache,
    selection: &SelectionState,
    indent: usize,
    inner_w: usize,
    revealed: bool,
) {
    let block_idx = 1usize;
    // Explicit tool errors are terminal results, not the successful shape the
    // presenter normally renders. In particular, a failed edit has no Patch;
    // deriving a diff from its call arguments would show an intended change
    // that never reached disk and hide the actionable failure message.
    if matches!(
        structured,
        Some(
            nuo_protocol::ToolOutput::Error { .. }
                | nuo_protocol::ToolOutput::PermissionDenied { .. }
        )
    ) {
        draw_tool_error(ctx, mi, block_idx, output, selection, indent, inner_w);
        return;
    }

    // Defense in depth: a view outside the bounded contract degrades to its
    // size-capped plain-text fallback, never reaching the tree renderer.
    if let Some(nuo_protocol::ToolOutput::View { view, .. }) = structured
        && !view.is_valid()
    {
        let fallback = nuo_ui_view::bounded_fallback(view, nuo_ui_view::UI_VIEW_DEGRADED_BYTES);
        draw_code_content(
            ctx,
            mi,
            block_idx,
            fallback,
            1,
            None,
            nuo_ui_primitives::syntax::Language::Plain,
            selection,
            indent,
            inner_w,
        );
        return;
    }

    // Tool-agnostic declarative plugin view ([ADR-0021]): any tool emitting
    // `ToolOutput::View` renders through the universal primitive interpreter
    // (which delegates `Terminal` -> `draw_command_content`, `Diff` ->
    // `draw_diff_content`, `Code` -> `draw_code_content`, etc.).
    if let Some(nuo_protocol::ToolOutput::View { view, .. }) = structured {
        ui_view::draw_ui_view_content(
            ctx, mi, message_id, block_idx, view, diff_cache, selection, indent, inner_w, revealed,
        );
        return;
    }

    let kind = crate::tools::result_kind(structured);
    match kind {
        ResultKind::Listing => {
            draw_listing_content(ctx, mi, block_idx, output, selection, indent, inner_w)
        }
        ResultKind::Matches => {
            let pattern = match structured {
                Some(nuo_protocol::ToolOutput::Matches { pattern, .. }) => Some(pattern.as_str()),
                _ => None,
            };
            draw_matches_content(
                ctx, mi, block_idx, output, pattern, selection, indent, inner_w,
            )
        }
        ResultKind::Image => {
            if let Some(view) = structured.and_then(nuo_protocol::ToolOutput::to_ui_view) {
                ui_view::draw_ui_view_content(
                    ctx, mi, message_id, block_idx, &view, diff_cache, selection, indent, inner_w,
                    revealed,
                );
            } else {
                draw_image_content(
                    ctx, mi, block_idx, output, structured, selection, indent, inner_w,
                );
            }
        }
        ResultKind::Command => {
            if let Some(mut view) = structured.and_then(nuo_protocol::ToolOutput::to_ui_view) {
                if let nuo_ui_view::UiNode::Terminal { command, .. } = &mut view.root
                    && command.is_empty()
                {
                    *command =
                        crate::tools::shell_output::command_invocation(structured, arguments);
                }
                ui_view::draw_ui_view_content(
                    ctx, mi, message_id, block_idx, &view, diff_cache, selection, indent, inner_w,
                    revealed,
                );
            } else {
                let command = crate::tools::shell_output::command_invocation(structured, arguments);
                let shell_view =
                    crate::tools::shell_output::ShellOutput::derive(output, structured);
                draw_command_content(
                    ctx,
                    mi,
                    block_idx,
                    &shell_view,
                    &command,
                    selection,
                    indent,
                    inner_w,
                    revealed,
                );
            }
        }
        ResultKind::Code => {
            let (raw_content, raw_start_line, explicit_lang) = match structured {
                Some(nuo_protocol::ToolOutput::Code {
                    text,
                    start_line,
                    lang,
                    ..
                }) => (text.as_str(), *start_line, lang.as_deref()),
                _ => (output, 0, None),
            };

            let normalized = normalize_code_content(raw_content, raw_start_line, arguments);

            // The file path is authoritative for file content; `lang` is a
            // narrow extension hint (e.g. `"rs"`) whose whole job is the
            // language-tag line. Preferring the path keeps syntax highlighting
            // when the hint is a bare extension that `from_path` can't resolve.
            let path_lang = serde_json::from_str::<serde_json::Value>(arguments)
                .ok()
                .and_then(|v| {
                    v.get("path")
                        .or_else(|| v.get("file_path"))
                        .or_else(|| v.get("filename"))
                        .or_else(|| v.get("file"))
                        .and_then(|p| p.as_str())
                        .map(nuo_ui_primitives::syntax::Language::from_path)
                })
                .or_else(|| {
                    normalized
                        .detected_path
                        .as_deref()
                        .map(nuo_ui_primitives::syntax::Language::from_path)
                });
            let syntax_lang = path_lang
                .or_else(|| explicit_lang.map(nuo_ui_primitives::syntax::Language::from_path))
                .unwrap_or(nuo_ui_primitives::syntax::Language::Plain);

            draw_code_content(
                ctx,
                mi,
                block_idx,
                &normalized.content,
                normalized.start_line,
                explicit_lang,
                syntax_lang,
                selection,
                indent,
                inner_w,
            )
        }
        ResultKind::Diff => {
            if let Some(view) = structured.and_then(nuo_protocol::ToolOutput::to_ui_view) {
                ui_view::draw_ui_view_content(
                    ctx, mi, message_id, block_idx, &view, diff_cache, selection, indent, inner_w,
                    revealed,
                );
            }
        }
        ResultKind::WebSearch => {
            draw_web_search_content(
                ctx, mi, block_idx, output, arguments, structured, selection, indent, inner_w,
            );
        }
        ResultKind::WebArticle => {
            draw_web_article_content(
                ctx, mi, block_idx, output, arguments, structured, selection, indent, inner_w,
            );
        }
    }
}

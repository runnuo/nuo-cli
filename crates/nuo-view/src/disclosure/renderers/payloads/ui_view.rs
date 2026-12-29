//! Universal, tool-agnostic [`UiView`](nuo_ui_view::UiView) renderer for `nuo-view` (TUI, [ADR-0021]).
//!
//! Renders any pure-data [`UiView`](nuo_ui_view::UiView) emitted by a Tool Plugin onto `graticule_canvas`
//! without per-tool hardcoding. Supports syntax-highlighted `Code` blocks,
//! mouse text selection via [`SelectionState`], and forward-compatible
//! degradation to [`UiView::fallback`](nuo_ui_view::UiView::fallback) for unknown node variants.

mod list;

use graticule_canvas::{Color, Line, Modifier, Span, Style};
use nuo_protocol::ToolOutput;
use nuo_ui_primitives::Theme;
use nuo_ui_primitives::syntax::Language;
use nuo_ui_view::{PatchOp, StackDirection, UiCanvasOp, UiKeyValue, UiNode, UiTone, UiTreeNode};
use unicode_width::UnicodeWidthStr;

use crate::disclosure::renderers::base::{RenderCtx, nonempty_wrapped};
use crate::disclosure::renderers::payloads::{
    SelectableText, draw_code_content, draw_command_content, draw_diff_content,
};
use crate::model::selection::SelectionState;
use crate::text_layout::{
    WrappedLine, block_selection_range, line_selection, line_spans, padded_tail, wrap_text,
};
use crate::tools::DiffCache;
use crate::tools::shell_output::{ShellOutput, terminal_node_parts};

fn tone_color(tone: UiTone, theme: &Theme) -> Color {
    match tone {
        UiTone::Default => theme.text,
        UiTone::Muted => theme.muted(),
        UiTone::Accent => theme.info(),
        UiTone::Success => theme.ok(),
        UiTone::Warning => theme.warn(),
        UiTone::Danger => theme.err(),
    }
}

fn resolve_syntax_lang(lang: Option<&str>) -> Language {
    let Some(raw) = lang.map(str::trim).filter(|s| !s.is_empty()) else {
        return Language::Plain;
    };
    let lower = raw.to_ascii_lowercase();
    match lower.as_str() {
        "rust" | "rs" => Language::Rust,
        "typescript" | "ts" | "tsx" => Language::TypeScript,
        "javascript" | "js" | "jsx" => Language::JavaScript,
        "python" | "py" => Language::Python,
        "go" | "golang" => Language::Go,
        "json" | "jsonc" => Language::Json,
        "toml" => Language::Toml,
        "yaml" | "yml" => Language::Yaml,
        "sh" | "bash" | "zsh" | "shell" => Language::Shell,
        "html" | "htm" => Language::Html,
        "css" | "scss" => Language::Css,
        "md" | "markdown" => Language::Markdown,
        _ => Language::from_path(format!("file.{lower}")),
    }
}

struct ViewDrawState<'a> {
    mi: usize,
    message_id: u64,
    block_idx: usize,
    selection: &'a SelectionState,
    sel_range: Option<(usize, Option<usize>)>,
    diff_cache: &'a mut DiffCache,
    revealed: bool,
    text: SelectableText,
    root_terminal: bool,
    numbered: bool,
    fallback_shown: bool,
}

impl<'a> ViewDrawState<'a> {
    fn new(
        mi: usize,
        message_id: u64,
        block_idx: usize,
        selection: &'a SelectionState,
        diff_cache: &'a mut DiffCache,
        revealed: bool,
    ) -> Self {
        let sel_range = block_selection_range(selection, mi, block_idx);
        Self {
            mi,
            message_id,
            block_idx,
            selection,
            sel_range,
            diff_cache,
            revealed,
            text: SelectableText::default(),
            root_terminal: false,
            numbered: false,
            fallback_shown: false,
        }
    }
}

/// Live typed events and persisted views enter the same renderer. Borrow
/// explicit views directly so invalid trees need no recursive clone before
/// validation. Never infer a payload's shape from arguments or raw output.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_tool_result(
    ctx: &mut RenderCtx<'_, '_>,
    mi: usize,
    message_id: u64,
    output: &str,
    structured: Option<&ToolOutput>,
    diff_cache: &mut DiffCache,
    selection: &SelectionState,
    indent: usize,
    inner_w: usize,
    revealed: bool,
) {
    let projected;
    let view = match structured {
        Some(ToolOutput::View { view, .. }) => Some(view),
        other => {
            projected = other.and_then(ToolOutput::to_ui_view);
            projected.as_ref()
        }
    };
    let block_idx = crate::model::layout::TOOL_OUTPUT_BLOCK_IDX;
    let mut state = ViewDrawState::new(mi, message_id, block_idx, selection, diff_cache, revealed);
    let Some(view) = view else {
        emit_styled_text(
            ctx,
            &mut state,
            output.trim_end_matches(['\r', '\n']),
            Style::default().fg(ctx.theme.text),
            indent,
            inner_w.max(1),
        );
        return;
    };
    let regions_before = ctx.layout_map.regions().len();
    if !crate::tools::supported_view(view) {
        let fallback = nuo_ui_view::bounded_fallback(view, nuo_ui_view::UI_VIEW_DEGRADED_BYTES);
        emit_styled_text(
            ctx,
            &mut state,
            fallback,
            Style::default().fg(ctx.theme.text),
            indent,
            inner_w.max(1),
        );
    } else {
        // Only root terminals have the invocation and log blocks in the
        // document. Nested terminals share the enclosing view's offsets.
        state.numbered = ctx.numbered_links.is_some_and(|contracts| {
            view.link_list_contract()
                .is_some_and(|c| contracts.contains(c))
        });
        state.root_terminal = matches!(view.root, UiNode::Terminal { .. });
        render_node(
            ctx,
            &mut state,
            &view.root,
            &view.fallback,
            indent,
            inner_w.max(1),
        );
    }
    if !state.root_terminal && ctx.layout_map.regions().len() > regions_before {
        ctx.layout_map
            .record_rendered_block(mi, block_idx, state.text.finish());
    }
}

fn emit_styled_text(
    ctx: &mut RenderCtx<'_, '_>,
    state: &mut ViewDrawState<'_>,
    text: &str,
    style: Style,
    indent: usize,
    inner_w: usize,
) {
    let bg = ctx.theme.code_surface();
    let pad = Style::default().bg(bg);
    let prefix = " ".repeat(indent);
    let w = inner_w.max(1);
    let line_style = style.bg(bg);

    for raw_line in text.split('\n') {
        let line_start = state.text.push(raw_line);
        let wrapped = nonempty_wrapped(wrap_text(raw_line, w));
        for wl in wrapped {
            let abs_wl = WrappedLine {
                text: wl.text,
                start_byte: line_start + wl.start_byte,
                end_byte: line_start + wl.end_byte,
            };
            let local_sel = line_selection(state.sel_range, &abs_wl);
            let used = indent + abs_wl.text.width();
            let mut line = line_spans(
                &prefix,
                pad,
                &abs_wl.text,
                local_sel,
                line_style,
                ctx.theme.selected(),
            );
            line.spans
                .push(Span::styled(padded_tail(ctx.full_width, used), pad));
            ctx.paint_text_row(line, state.mi, state.block_idx, &abs_wl, indent as u16, &[]);
        }
    }
}

fn emit_spans_row(ctx: &mut RenderCtx<'_, '_>, mut spans: Vec<Span<'static>>, indent: usize) {
    let bg = ctx.theme.code_surface();
    let pad = Style::default().bg(bg);
    let mut used = indent;
    for s in &spans {
        used += s.content.width();
    }
    let mut full = Vec::with_capacity(spans.len() + 2);
    full.push(Span::styled(" ".repeat(indent), pad));
    full.append(&mut spans);
    full.push(Span::styled(padded_tail(ctx.full_width, used), pad));
    ctx.paint(Line::from(full));
}

fn render_node(
    ctx: &mut RenderCtx<'_, '_>,
    state: &mut ViewDrawState<'_>,
    node: &UiNode,
    fallback: &str,
    indent: usize,
    inner_w: usize,
) {
    let bg = ctx.theme.code_surface();
    let base = Style::default().bg(bg).fg(ctx.theme.text);
    let muted = Style::default().bg(bg).fg(ctx.theme.muted());

    match node {
        UiNode::Stack {
            direction,
            children,
            ..
        } => match direction {
            StackDirection::Column => {
                for child in children {
                    render_node(ctx, state, child, fallback, indent, inner_w);
                }
            }
            StackDirection::Row => {
                let mut inline_spans = Vec::new();
                let mut complex_children = Vec::new();
                for child in children {
                    match child {
                        UiNode::Badge { label, tone, .. } => {
                            if !inline_spans.is_empty() {
                                inline_spans.push(Span::styled(" ", base));
                            }
                            let c = tone_color(*tone, ctx.theme);
                            inline_spans.push(Span::styled(
                                format!("[{label}]"),
                                Style::default().bg(bg).fg(c).add_modifier(Modifier::BOLD),
                            ));
                        }
                        UiNode::Text { content, tone, .. } => {
                            if !inline_spans.is_empty() {
                                inline_spans.push(Span::styled(" ", base));
                            }
                            let c = tone_color(*tone, ctx.theme);
                            inline_spans
                                .push(Span::styled(content.clone(), Style::default().bg(bg).fg(c)));
                        }
                        other => complex_children.push(other),
                    }
                }
                if !inline_spans.is_empty() {
                    emit_spans_row(ctx, inline_spans, indent);
                }
                for child in complex_children {
                    render_node(ctx, state, child, fallback, indent, inner_w);
                }
            }
        },
        UiNode::Section {
            title,
            subtitle,
            children,
            ..
        } => {
            let mut spans = vec![Span::styled(
                title.clone(),
                Style::default()
                    .bg(bg)
                    .fg(ctx.theme.heading())
                    .add_modifier(Modifier::BOLD),
            )];
            if let Some(sub) = subtitle
                && !sub.is_empty()
            {
                spans.push(Span::styled(format!("  {sub}"), muted));
            }
            emit_spans_row(ctx, spans, indent);
            let child_indent = indent + 2;
            let child_w = inner_w.saturating_sub(2).max(1);
            for child in children {
                render_node(ctx, state, child, fallback, child_indent, child_w);
            }
        }
        UiNode::Tabs { tabs, .. } => {
            for tab in tabs {
                emit_spans_row(
                    ctx,
                    vec![Span::styled(
                        format!("[{}]", tab.title),
                        Style::default()
                            .bg(bg)
                            .fg(ctx.theme.info())
                            .add_modifier(Modifier::BOLD),
                    )],
                    indent,
                );
                render_node(
                    ctx,
                    state,
                    &tab.content,
                    fallback,
                    indent + 2,
                    inner_w.saturating_sub(2).max(1),
                );
            }
        }
        UiNode::Text { content, tone, .. } => {
            let style = Style::default().bg(bg).fg(tone_color(*tone, ctx.theme));
            emit_styled_text(ctx, state, content, style, indent, inner_w);
        }
        UiNode::Markdown { content, .. } => {
            let mut fenced = false;
            for line in content.split('\n') {
                let trimmed = line.trim_start();
                let style = if trimmed.starts_with("```") {
                    fenced = !fenced;
                    muted
                } else if !fenced && trimmed.starts_with('#') {
                    base.fg(ctx.theme.heading()).add_modifier(Modifier::BOLD)
                } else if !fenced && trimmed.starts_with('>') {
                    muted
                } else {
                    base
                };
                emit_styled_text(ctx, state, line, style, indent, inner_w);
            }
        }
        UiNode::Badge { label, tone, .. } => {
            let c = tone_color(*tone, ctx.theme);
            emit_spans_row(
                ctx,
                vec![Span::styled(
                    format!("[{label}]"),
                    Style::default().bg(bg).fg(c).add_modifier(Modifier::BOLD),
                )],
                indent,
            );
        }
        UiNode::KeyValue { items, .. } => {
            render_key_values(ctx, state, items, indent, inner_w);
        }
        UiNode::Code {
            lang,
            content,
            start_line,
            truncated,
            ..
        } => {
            let syntax_lang = resolve_syntax_lang(lang.as_deref());
            draw_code_content(
                ctx,
                state.mi,
                state.block_idx,
                content,
                state.text.push(content),
                start_line.unwrap_or(1),
                lang.as_deref(),
                syntax_lang,
                state.selection,
                indent,
                inner_w,
            );
            if *truncated {
                emit_styled_text(
                    ctx,
                    state,
                    "[truncated]",
                    Style::default().bg(bg).fg(ctx.theme.warn()),
                    indent,
                    inner_w,
                );
            }
        }
        UiNode::Diff {
            path,
            op,
            old,
            new,
            start_line,
            warnings,
            ..
        } => {
            render_diff(
                ctx,
                state,
                path,
                op,
                old,
                new,
                *start_line,
                warnings,
                fallback,
                indent,
                inner_w,
            );
        }
        UiNode::Terminal { .. } => {
            if let Some(parts) = terminal_node_parts(node) {
                let shell_view = ShellOutput::from_terminal(&parts);
                draw_command_content(
                    ctx,
                    state.mi,
                    state.block_idx,
                    &shell_view,
                    parts.command,
                    state.selection,
                    indent,
                    inner_w,
                    state.revealed,
                    (!state.root_terminal).then_some(&mut state.text),
                );
            }
        }
        UiNode::Table {
            columns,
            rows,
            caption,
            truncated,
            ..
        } => {
            render_table(
                ctx,
                state,
                columns,
                rows,
                caption.as_deref(),
                *truncated,
                indent,
                inner_w,
            );
        }
        UiNode::Tree {
            nodes,
            caption,
            truncated,
            ..
        } => {
            if let Some(cap) = caption {
                emit_styled_text(ctx, state, cap, muted, indent, inner_w);
            }
            render_tree_nodes(ctx, state, nodes, 0, indent, inner_w);
            if *truncated {
                emit_styled_text(
                    ctx,
                    state,
                    "[truncated]",
                    Style::default().bg(bg).fg(ctx.theme.warn()),
                    indent,
                    inner_w,
                );
            }
        }
        UiNode::List {
            items,
            caption,
            truncated,
            ..
        } => {
            list::render_list(
                ctx,
                state,
                items,
                caption.as_deref(),
                *truncated,
                indent,
                inner_w,
            );
        }
        UiNode::Image {
            mime,
            alt,
            bytes_len,
            ..
        } => {
            let mut spans = vec![Span::styled(
                format!("[{mime}]"),
                Style::default()
                    .bg(bg)
                    .fg(ctx.theme.info())
                    .add_modifier(Modifier::BOLD),
            )];
            if let Some(bytes) = bytes_len {
                spans.push(Span::styled(format!(" {bytes} B"), muted));
            }
            if let Some(alt) = alt
                && !alt.is_empty()
            {
                spans.push(Span::styled(format!("  {alt}"), base));
            }
            emit_spans_row(ctx, spans, indent);
        }
        UiNode::Progress {
            message,
            current,
            total,
            ..
        } => {
            let mut spans = Vec::new();
            if let (Some(cur), Some(tot)) = (current, total)
                && *tot > 0
            {
                let pct = (cur.saturating_mul(100) / tot).min(100);
                spans.push(Span::styled(
                    format!("[{pct}%] "),
                    Style::default()
                        .bg(bg)
                        .fg(ctx.theme.info())
                        .add_modifier(Modifier::BOLD),
                ));
                spans.push(Span::styled(format!("{cur}/{tot} "), muted));
            }
            if !message.is_empty() {
                spans.push(Span::styled(message.clone(), base));
            }
            if !spans.is_empty() {
                emit_spans_row(ctx, spans, indent);
            }
        }
        UiNode::Canvas {
            width,
            height,
            title,
            description,
            ops,
            ..
        } => {
            let mut spans = vec![Span::styled(
                format!("[canvas {width}×{height}]"),
                Style::default()
                    .bg(bg)
                    .fg(ctx.theme.info())
                    .add_modifier(Modifier::BOLD),
            )];
            if let Some(title) = title
                && !title.is_empty()
            {
                spans.push(Span::styled(
                    format!("  {title}"),
                    Style::default()
                        .bg(bg)
                        .fg(ctx.theme.heading())
                        .add_modifier(Modifier::BOLD),
                ));
            }
            spans.push(Span::styled(format!("  ({} ops)", ops.len()), muted));
            emit_spans_row(ctx, spans, indent);
            if let Some(desc) = description
                && !desc.is_empty()
            {
                emit_styled_text(
                    ctx,
                    state,
                    desc,
                    muted,
                    indent + 2,
                    inner_w.saturating_sub(2),
                );
            }
            let labels: Vec<&str> = ops
                .iter()
                .filter_map(|op| match op {
                    UiCanvasOp::Label { text, .. } if !text.trim().is_empty() => {
                        Some(text.as_str())
                    }
                    _ => None,
                })
                .collect();
            const MAX_SUMMARY_LABELS: usize = 8;
            for label in labels.iter().take(MAX_SUMMARY_LABELS) {
                emit_styled_text(
                    ctx,
                    state,
                    &format!("• {label}"),
                    base,
                    indent + 2,
                    inner_w.saturating_sub(2),
                );
            }
            if labels.len() > MAX_SUMMARY_LABELS {
                emit_styled_text(
                    ctx,
                    state,
                    &format!("… +{} more labels", labels.len() - MAX_SUMMARY_LABELS),
                    muted,
                    indent + 2,
                    inner_w.saturating_sub(2),
                );
            }
        }
        UiNode::Unknown => {} // Entire view was checked before dispatch.
    }
}

fn render_key_values(
    ctx: &mut RenderCtx<'_, '_>,
    state: &mut ViewDrawState<'_>,
    items: &[UiKeyValue],
    indent: usize,
    inner_w: usize,
) {
    let bg = ctx.theme.code_surface();
    let key_w = items
        .iter()
        .map(|kv| kv.key.width())
        .max()
        .unwrap_or(0)
        .min(inner_w / 2);
    for item in items {
        let pad_spaces = " ".repeat(key_w.saturating_sub(item.key.width()));
        let line = format!("{}{pad_spaces} : {}", item.key, item.value);
        let style = Style::default().bg(bg).fg(tone_color(item.tone, ctx.theme));
        emit_styled_text(ctx, state, &line, style, indent, inner_w);
    }
}

#[allow(clippy::too_many_arguments)]
fn render_diff(
    ctx: &mut RenderCtx<'_, '_>,
    state: &mut ViewDrawState<'_>,
    path: &str,
    _op: &PatchOp,
    old: &str,
    new: &str,
    start_line: usize,
    warnings: &[String],
    fallback: &str,
    indent: usize,
    inner_w: usize,
) {
    let lang = Language::from_path(path);
    // Paths describe the producer's workspace. A remote view cannot
    // instruct this client to read a local file to guess an offset.
    let start = if start_line.checked_add(old.len().max(new.len())).is_some() {
        start_line.max(1)
    } else {
        1
    };
    let hunks = state.diff_cache.patch(state.message_id, old, new, start);
    for warning in warnings {
        let text = format!("Warning: {warning}");
        let bg = ctx.theme.code_surface();
        let style = Style::default().bg(bg).fg(ctx.theme.warn());
        emit_styled_text(ctx, state, &text, style, indent, inner_w);
    }
    if hunks.is_empty() && !fallback.trim().is_empty() && !state.fallback_shown {
        state.fallback_shown = true;
        emit_styled_text(
            ctx,
            state,
            fallback,
            Style::default().fg(ctx.theme.text),
            indent,
            inner_w,
        );
    } else {
        draw_diff_content(ctx, hunks.as_ref(), indent, inner_w, lang);
    }
}

#[allow(clippy::too_many_arguments)]
fn render_table(
    ctx: &mut RenderCtx<'_, '_>,
    state: &mut ViewDrawState<'_>,
    columns: &[String],
    rows: &[Vec<String>],
    caption: Option<&str>,
    truncated: bool,
    indent: usize,
    inner_w: usize,
) {
    let bg = ctx.theme.code_surface();
    let muted = Style::default().bg(bg).fg(ctx.theme.muted());
    let header_style = Style::default()
        .bg(bg)
        .fg(ctx.theme.heading())
        .add_modifier(Modifier::BOLD);
    let base = Style::default().bg(bg).fg(ctx.theme.text);

    if let Some(cap) = caption {
        emit_styled_text(ctx, state, cap, muted, indent, inner_w);
    }
    let col_count = columns
        .len()
        .max(rows.iter().map(Vec::len).max().unwrap_or(0));
    if col_count == 0 {
        return;
    }

    let mut widths = vec![0usize; col_count];
    for (i, col) in columns.iter().enumerate() {
        widths[i] = widths[i].max(col.width());
    }
    for row in rows {
        for (i, cell) in row.iter().enumerate() {
            if i < col_count {
                widths[i] = widths[i].max(cell.width());
            }
        }
    }

    // A single long value must not multiply into a full-width padding
    // allocation on every other row. Ragged rows omit absent trailing cells.
    let ascii = ctx.theme.glyphs.border_v == "|";
    let separator = if ascii { " | " } else { " │ " };
    let cross = if ascii { "-+-" } else { "─┼─" };
    let max_pad = inner_w / col_count;
    let format_row = |cells: &[String]| -> String {
        (0..cells.len())
            .map(|i| {
                let cell = cells.get(i).map(String::as_str).unwrap_or("");
                let pad = " ".repeat(widths[i].min(max_pad).saturating_sub(cell.width()));
                format!("{cell}{pad}")
            })
            .collect::<Vec<_>>()
            .join(separator)
    };

    if !columns.is_empty() {
        emit_styled_text(
            ctx,
            state,
            &format_row(columns),
            header_style,
            indent,
            inner_w,
        );
        let rule = widths
            .iter()
            .map(|w| ctx.theme.glyphs.border_h.repeat((*w).min(max_pad).max(1)))
            .collect::<Vec<_>>()
            .join(cross);
        emit_styled_text(ctx, state, &rule, muted, indent, inner_w);
    }
    for row in rows {
        emit_styled_text(ctx, state, &format_row(row), base, indent, inner_w);
    }
    if truncated {
        emit_styled_text(
            ctx,
            state,
            "[truncated]",
            Style::default().bg(bg).fg(ctx.theme.warn()),
            indent,
            inner_w,
        );
    }
}

fn render_tree_nodes(
    ctx: &mut RenderCtx<'_, '_>,
    state: &mut ViewDrawState<'_>,
    nodes: &[UiTreeNode],
    depth: usize,
    indent: usize,
    inner_w: usize,
) {
    let bg = ctx.theme.code_surface();
    let pad = "  ".repeat(depth);
    let ascii = ctx.theme.glyphs.border_v == "|";
    let join = if ascii { " - " } else { " — " };
    for node in nodes {
        let marker = if node.children.is_empty() {
            ctx.theme.glyphs.bullet
        } else if ascii {
            ">"
        } else {
            "▸"
        };
        let line = match &node.detail {
            Some(d) if !d.is_empty() => format!("{pad}{marker} {}{join}{d}", node.label),
            _ => format!("{pad}{marker} {}", node.label),
        };
        let style = Style::default().bg(bg).fg(tone_color(node.tone, ctx.theme));
        emit_styled_text(ctx, state, &line, style, indent, inner_w);
        if !node.children.is_empty() {
            render_tree_nodes(ctx, state, &node.children, depth + 1, indent, inner_w);
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use graticule_canvas::{CellGrid, Damage, Rect};
    use nuo_ui_view::{ShellStream, UiIntent, UiListItem, UiTab, UiTerminalLine, UiView};

    fn render_to_lines_and_regions(view: &UiView, width: u16, height: u16) -> (Vec<String>, usize) {
        let (lines, layout) = render_result(
            &nuo_protocol::ToolOutput::View {
                text: "model-only".into(),
                view: view.clone(),
                failed: false,
            },
            width,
            height,
            &Theme::default(),
        );
        (lines, layout.regions().len())
    }

    pub(in crate::disclosure::renderers::payloads) fn render_result(
        result: &nuo_protocol::ToolOutput,
        width: u16,
        height: u16,
        theme: &Theme,
    ) -> (Vec<String>, crate::model::layout::LayoutMap) {
        render_links(result, width, height, theme, &Default::default())
    }

    #[test]
    fn numbered_links_require_the_exact_contract() {
        let view: nuo_ui_view::UiView =
            serde_json::from_str(nuo_ui_view::LINK_LIST_FIXTURE).unwrap();
        let result = ToolOutput::view("Example", view);
        for (contract, numbered) in [("web.search@1", true), ("web.search@2", false)] {
            let (lines, _) = render_links(
                &result,
                50,
                12,
                &Theme::default(),
                &[contract.into()].into(),
            );
            let text = lines.join("\n");
            assert_eq!(
                text.contains("1. [example.com] Example"),
                numbered,
                "{text}"
            );
            assert_eq!(text.matches("https://example.com").count(), 1);
        }
    }

    fn render_links(
        result: &ToolOutput,
        width: u16,
        height: u16,
        theme: &Theme,
        contracts: &std::collections::BTreeSet<String>,
    ) -> (Vec<String>, crate::model::layout::LayoutMap) {
        let area = Rect::new(0, 0, width, height);
        let mut grid = CellGrid::new(width, height);
        let mut damage = Damage::new(height);
        let mut frame = graticule_canvas::Frame::new(&mut grid, &mut damage);
        let mut layout_map = crate::model::layout::LayoutMap::default();
        let mut skip_rows = 0usize;
        let mut y = 0u16;
        let mut content_lines = 0usize;
        let mut wrap = crate::text_layout::BlockWrapCache::default();
        let time_format = nuo_ui_primitives::time::TimeFormat::utc();
        let selection = SelectionState::default();
        let mut ctx = RenderCtx::from_cursor(
            &mut frame,
            area,
            width as usize,
            theme,
            &mut layout_map,
            &mut skip_rows,
            &mut y,
            &mut content_lines,
            &mut wrap,
            &time_format,
        );
        ctx.numbered_links = Some(contracts);
        let mut diff_cache = DiffCache::default();
        crate::disclosure::renderers::payloads::draw_tool_result(
            &mut ctx,
            0,
            0,
            &result.to_text(),
            Some(result),
            &mut diff_cache,
            &selection,
            2,
            (width as usize).saturating_sub(2),
            false,
        );
        let lines = (0..y)
            .map(|row| {
                (0..width)
                    .map(|col| grid.get(col, row).map(|c| c.symbol.as_str()).unwrap_or(" "))
                    .collect::<String>()
                    .trim_end()
                    .to_string()
            })
            .collect();
        (lines, layout_map)
    }

    #[test]
    fn conformance_fixtures_render_without_panicking_and_unknown_uses_fallback() {
        for raw in nuo_ui_view::CONFORMANCE_FIXTURES {
            let view: UiView = serde_json::from_str(raw).expect("fixture parses");
            let (lines, _) = render_to_lines_and_regions(&view, 80, 120);
            let joined = lines.join("\n");
            assert!(!joined.trim().is_empty(), "fixture must paint rows");
            if !view.is_valid() {
                panic!("conformance fixture must be within the bounded contract");
            }
            if matches!(view.root, UiNode::Unknown) {
                assert!(
                    joined.contains(&view.fallback),
                    "unknown node must degrade to fallback: {joined}"
                );
            } else {
                assert!(
                    joined.contains("[canvas 320×140]") && joined.contains("P99 38ms"),
                    "canvas conformance fixture must render structured summary: {joined}"
                );
            }
        }
    }

    #[test]
    #[ignore = "requires NUO_TEST_CLIENT_EVIDENCE from an installed workflow"]
    fn installed_workflow_report_is_readable_and_passive() {
        let dir = std::env::var_os("NUO_TEST_CLIENT_EVIDENCE").expect("client evidence directory");
        let file = std::path::PathBuf::from(dir).join("view.json");
        let mut view: UiView = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
        assert!(view.is_valid());
        assert_eq!(view.fallback, "Draft retained");
        let check = |view: &UiView, expected: &str| {
            for width in [32, 80] {
                let result = ToolOutput::view("model-only", view.clone());
                let (lines, layout) = render_result(&result, width, 16, &Theme::default());
                assert_eq!(lines.join("\n").trim(), expected);
                assert!(
                    layout
                        .regions()
                        .iter()
                        .any(|region| region.is_text_region())
                );
                assert!(layout.interactive_targets().is_empty());
                assert!((0..16).all(|y| (0..width).all(|x| layout.link_at(x, y).is_none())));
            }
        };
        check(&view, "Draft retained");
        // Distinguish the structured text from the host's identical fallback.
        view.fallback = "Plain report".into();
        check(&view, "Draft retained");
        view.root = UiNode::Unknown;
        check(&view, "Plain report");
    }

    #[test]
    fn invalid_view_degrades_to_bounded_fallback() {
        let mut node = UiNode::text("leaf", "deep");
        for i in 0..(nuo_ui_view::UI_VIEW_MAX_DEPTH + 4) {
            node = UiNode::Stack {
                id: format!("s{i}"),
                direction: Default::default(),
                children: vec![node],
            };
        }
        let view = UiView::new(node, "degraded fallback");
        assert!(!view.is_valid());
        let (lines, regions) = render_to_lines_and_regions(&view, 80, 20);
        assert!(lines.join("\n").contains("degraded fallback"));
        assert!(regions > 0, "fallback rows remain selectable");
    }

    #[test]
    fn glyph_profile_changes_decorations_only() {
        let view = UiView::new(
            UiNode::column(
                "root",
                vec![
                    UiNode::table(
                        "t",
                        vec!["X".into(), "Y".into()],
                        vec![vec!["1".into(), "2".into()]],
                    ),
                    UiNode::Tree {
                        id: "tree".into(),
                        nodes: vec![
                            UiTreeNode::new("a", "src")
                                .with_detail("folder")
                                .with_children(vec![UiTreeNode::new("b", "lib.rs")]),
                        ],
                        caption: None,
                        truncated: false,
                    },
                    UiNode::list(
                        "list",
                        vec![UiListItem::new("file").with_intent(UiIntent::OpenFile {
                            path: "src/lib.rs".into(),
                            line: Some(4),
                        })],
                    ),
                    UiNode::text("user", "café"),
                ],
            ),
            "fallback",
        );
        let result = nuo_protocol::ToolOutput::View {
            text: String::new(),
            view,
            failed: false,
        };
        for (glyphs, fragments) in [
            (
                graticule_canvas::ASCII_GLYPHS,
                [
                    "X | Y",
                    "-+-",
                    "> src - folder",
                    "* lib.rs",
                    "-> src/lib.rs:4",
                ],
            ),
            (
                graticule_canvas::UNICODE_GLYPHS,
                [
                    "X │ Y",
                    "─┼─",
                    "▸ src — folder",
                    "• lib.rs",
                    "→ src/lib.rs:4",
                ],
            ),
        ] {
            let theme = Theme {
                glyphs,
                ..Default::default()
            };
            let joined = render_result(&result, 80, 40, &theme).0.join("\n");
            assert!(joined.contains("café"));
            if glyphs == graticule_canvas::ASCII_GLYPHS {
                assert!(joined.replace("café", "").is_ascii(), "{joined}");
            }
            for fragment in fragments {
                assert!(joined.contains(fragment), "{joined}");
            }
        }
    }

    #[test]
    fn url_intent_only_links_the_visible_web_address() {
        let url = "https://example.org/doc";
        let result = nuo_protocol::ToolOutput::View {
            text: String::new(),
            failed: false,
            view: UiView::new(
                UiNode::list(
                    "test",
                    vec![
                        UiListItem::new("external")
                            .with_detail(format!("{url}\nnotes"))
                            .with_intent(UiIntent::OpenUrl { url: url.into() }),
                        UiListItem::new("local").with_intent(UiIntent::OpenUrl {
                            url: "file:///tmp/local".into(),
                        }),
                    ],
                ),
                "fallback",
            ),
        };
        let (lines, layout) = render_result(&result, 80, 40, &Theme::default());
        assert_eq!(lines.join("\n").matches(url).count(), 1);
        assert_eq!(layout.link_at(4, 1).unwrap().url, url);
        for row in [0, 2, 3, 4] {
            assert!(layout.link_at(4, row).is_none());
        }
        assert!(layout.link_at(3, 1).is_none());
        assert!(layout.link_at(4 + url.len() as u16, 1).is_none());
    }

    #[test]
    fn url_as_label_renders_once_and_stays_clickable() {
        let url = "https://example.org/doc";
        let result = nuo_protocol::ToolOutput::view(
            "model text",
            UiView::new(
                UiNode::list(
                    "source",
                    vec![UiListItem::new(url).with_intent(UiIntent::OpenUrl { url: url.into() })],
                ),
                "fallback",
            ),
        );
        let (lines, layout) = render_result(&result, 80, 20, &Theme::default());
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].trim(), url);
        assert_eq!(layout.link_at(2, 0).unwrap().url, url);
    }

    #[test]
    fn unknown_node_in_a_tab_degrades_the_whole_view_before_exposing_links() {
        let url = "https://example.org/doc";
        let result = nuo_protocol::ToolOutput::view(
            "model text",
            UiView::new(
                UiNode::column(
                    "body",
                    vec![
                        UiNode::list(
                            "links",
                            vec![
                                UiListItem::new(url)
                                    .with_intent(UiIntent::OpenUrl { url: url.into() }),
                            ],
                        ),
                        UiNode::Tabs {
                            id: "tabs".into(),
                            tabs: vec![
                                UiTab {
                                    id: "visible".into(),
                                    title: "Known".into(),
                                    content: UiNode::text("text", "private"),
                                },
                                UiTab {
                                    id: "future".into(),
                                    title: "Other".into(),
                                    content: UiNode::Unknown,
                                },
                            ],
                        },
                    ],
                ),
                "plain",
            ),
        );
        let (lines, layout) = render_result(&result, 80, 20, &Theme::default());
        assert_eq!(lines.join("").trim(), "plain");
        assert!(layout.link_at(2, 0).is_none());
        assert_eq!(layout.rendered_block(0, 1), Some("plain"));
    }

    #[test]
    fn terminal_requires_a_supported_schema_and_only_root_logs_fold() {
        let log = UiNode::Terminal {
            id: "term".into(),
            command: "echo test".into(),
            lines: (0..300)
                .map(|i| UiTerminalLine {
                    stream: ShellStream::Out,
                    text: format!("log {i}"),
                })
                .collect(),
            exit: Some(0),
            termination: Default::default(),
            truncated: false,
            note: None,
        };
        let composite = UiView::new(UiNode::column("root", vec![log.clone()]), "fallback");
        let (lines, _) = render_to_lines_and_regions(&composite, 80, 340);
        assert!(lines.join("\n").contains("log 150"));
        let mut future = UiView::new(log, "fallback");
        future.version += 1;
        assert!(crate::tools::shell_output::terminal_parts(&future).is_none());
        let (lines, _) = render_to_lines_and_regions(&future, 80, 10);
        assert_eq!(lines.join("").trim(), "fallback");
    }

    #[test]
    fn tui_renders_composite_views_with_selection_regions() {
        let view = UiView::new(
            UiNode::column(
                "root",
                vec![
                    UiNode::code("c", Some("rust".into()), "pub fn main() {}", Some(10)),
                    UiNode::table(
                        "t",
                        vec!["Symbol".into(), "Line".into()],
                        vec![vec!["main".into(), "42".into()]],
                    ),
                    UiNode::Terminal {
                        id: "term".into(),
                        command: "echo hi".into(),
                        lines: vec![UiTerminalLine {
                            stream: ShellStream::Out,
                            text: "hi".into(),
                        }],
                        exit: Some(1),
                        termination: Default::default(),
                        truncated: false,
                        note: None,
                    },
                    UiNode::Tree {
                        id: "tr".into(),
                        nodes: vec![
                            UiTreeNode::new("a", "src")
                                .with_children(vec![UiTreeNode::new("b", "lib.rs")]),
                        ],
                        caption: None,
                        truncated: false,
                    },
                    UiNode::list("l", vec![UiListItem::new("item").with_checked(true)]),
                    UiNode::Tabs {
                        id: "tabs".into(),
                        tabs: vec![UiTab {
                            id: "t1".into(),
                            title: "Tab1".into(),
                            content: UiNode::text("tx", "inside tab"),
                        }],
                    },
                ],
            ),
            "fallback body",
        );

        let (lines, region_count) = render_to_lines_and_regions(&view, 80, 40);
        let joined = lines.join("\n");
        assert!(joined.contains("rust"));
        assert!(joined.contains("pub fn main() {}"));
        assert!(joined.contains("Symbol"));
        assert!(joined.contains("main"));
        assert!(joined.contains("$ echo hi"));
        assert!(joined.contains("exit 1 (general error)"));
        assert!(joined.contains("lib.rs"));
        assert!(joined.contains("[x] item"));
        assert!(joined.contains("[Tab1]"));
        assert!(!joined.contains("fallback body"));
        assert!(
            region_count > 5,
            "UiView rows must register selectable BlockRegions, got {region_count}"
        );
    }
}

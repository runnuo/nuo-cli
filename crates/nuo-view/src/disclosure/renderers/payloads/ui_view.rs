//! Universal, tool-agnostic [`UiView`] renderer for `nuo-view` (TUI, [ADR-0021]).
//!
//! Renders any pure-data [`UiView`] emitted by a Tool Plugin onto `graticule_canvas`
//! without per-tool hardcoding. Supports syntax-highlighted `Code` blocks,
//! mouse text selection via [`SelectionState`], and forward-compatible
//! degradation to [`UiView::fallback`] for unknown node variants.

use graticule_canvas::{Color, Line, Modifier, Span, Style};
use nuo_protocol::{
    PatchOp, ShellStream, StackDirection, UiKeyValue, UiListItem, UiNode, UiTone, UiTreeNode,
    UiView,
};
use nuo_ui_primitives::Theme;
use nuo_ui_primitives::syntax::Language;
use unicode_width::UnicodeWidthStr;

use crate::disclosure::renderers::base::{RenderCtx, nonempty_wrapped};
use crate::disclosure::renderers::payloads::draw_code_content;
use crate::model::selection::SelectionState;
use crate::text_layout::{
    WrappedLine, block_selection_range, line_selection, line_spans, padded_tail, wrap_text,
};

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
    block_idx: usize,
    selection: &'a SelectionState,
    sel_range: Option<(usize, Option<usize>)>,
    byte_cursor: usize,
}

impl<'a> ViewDrawState<'a> {
    fn new(mi: usize, block_idx: usize, selection: &'a SelectionState) -> Self {
        let sel_range = block_selection_range(selection, mi, block_idx);
        Self {
            mi,
            block_idx,
            selection,
            sel_range,
            byte_cursor: 0,
        }
    }
}

/// Render a declarative [`UiView`] into the expanded tool step body.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_ui_view_content(
    ctx: &mut RenderCtx<'_, '_>,
    mi: usize,
    block_idx: usize,
    view: &UiView,
    selection: &SelectionState,
    indent: usize,
    inner_w: usize,
) {
    let mut state = ViewDrawState::new(mi, block_idx, selection);
    render_node(
        ctx,
        &mut state,
        &view.root,
        &view.fallback,
        indent,
        inner_w.max(1),
    );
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
        let line_start = state.byte_cursor;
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
        state.byte_cursor += raw_line.len() + 1;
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
            emit_styled_text(ctx, state, content, base, indent, inner_w);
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
                indent,
                inner_w,
            );
        }
        UiNode::Terminal {
            command,
            lines,
            exit,
            truncated,
            note,
            ..
        } => {
            if !command.is_empty() {
                emit_styled_text(
                    ctx,
                    state,
                    &format!("$ {command}"),
                    Style::default()
                        .bg(bg)
                        .fg(ctx.theme.heading())
                        .add_modifier(Modifier::BOLD),
                    indent,
                    inner_w,
                );
            }
            for line in lines {
                let style = match line.stream {
                    ShellStream::Out => base,
                    ShellStream::Err => Style::default().bg(bg).fg(ctx.theme.err()),
                };
                emit_styled_text(ctx, state, &line.text, style, indent, inner_w);
            }
            if let Some(code) = exit {
                let c = if *code == 0 {
                    ctx.theme.ok()
                } else {
                    ctx.theme.err()
                };
                emit_styled_text(
                    ctx,
                    state,
                    &format!("exit {code}"),
                    Style::default().bg(bg).fg(c).add_modifier(Modifier::BOLD),
                    indent,
                    inner_w,
                );
            }
            if *truncated {
                emit_styled_text(
                    ctx,
                    state,
                    note.as_deref().unwrap_or("[truncated]"),
                    Style::default().bg(bg).fg(ctx.theme.warn()),
                    indent,
                    inner_w,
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
            render_list(
                ctx,
                state,
                items,
                caption.as_deref(),
                *truncated,
                indent,
                inner_w,
            );
        }
        UiNode::Unknown => {
            emit_styled_text(
                ctx,
                state,
                "[unsupported view node — showing fallback]",
                Style::default().bg(bg).fg(ctx.theme.warn()),
                indent,
                inner_w,
            );
            if !fallback.is_empty() {
                emit_styled_text(ctx, state, fallback, base, indent, inner_w);
            }
        }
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
    let key_w = items.iter().map(|kv| kv.key.width()).max().unwrap_or(0);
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
    op: &PatchOp,
    old: &str,
    new: &str,
    start_line: usize,
    warnings: &[String],
    indent: usize,
    inner_w: usize,
) {
    let bg = ctx.theme.code_surface();
    let (tag, color) = match op {
        PatchOp::Create => ("CREATE", ctx.theme.ok()),
        PatchOp::Edit => ("EDIT", ctx.theme.info()),
        PatchOp::Delete => ("DELETE", ctx.theme.err()),
    };
    let loc = if start_line > 0 {
        format!("{path}:{start_line}")
    } else {
        path.to_string()
    };
    emit_spans_row(
        ctx,
        vec![
            Span::styled(
                format!("[{tag}] "),
                Style::default()
                    .bg(bg)
                    .fg(color)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(loc, Style::default().bg(bg).fg(ctx.theme.text)),
        ],
        indent,
    );

    let diff = similar::TextDiff::from_lines(old, new);
    for change in diff.iter_all_changes() {
        let (sign, fg) = match change.tag() {
            similar::ChangeTag::Delete => ("- ", ctx.theme.err()),
            similar::ChangeTag::Insert => ("+ ", ctx.theme.ok()),
            similar::ChangeTag::Equal => ("  ", ctx.theme.muted()),
        };
        let text = format!("{sign}{}", change.value().trim_end_matches(['\r', '\n']));
        emit_styled_text(
            ctx,
            state,
            &text,
            Style::default().bg(bg).fg(fg),
            indent,
            inner_w,
        );
    }

    for w in warnings {
        emit_styled_text(
            ctx,
            state,
            &format!("Warning: {w}"),
            Style::default().bg(bg).fg(ctx.theme.warn()),
            indent,
            inner_w,
        );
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

    let format_row = |cells: &[String]| -> String {
        (0..col_count)
            .map(|i| {
                let cell = cells.get(i).map(String::as_str).unwrap_or("");
                let pad = " ".repeat(widths[i].saturating_sub(cell.width()));
                format!("{cell}{pad}")
            })
            .collect::<Vec<_>>()
            .join(" │ ")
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
            .map(|w| "─".repeat((*w).max(1)))
            .collect::<Vec<_>>()
            .join("─┼─");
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
    for node in nodes {
        let marker = if node.children.is_empty() {
            "•"
        } else {
            "▸"
        };
        let line = match &node.detail {
            Some(d) if !d.is_empty() => format!("{pad}{marker} {} — {d}", node.label),
            _ => format!("{pad}{marker} {}", node.label),
        };
        let style = Style::default().bg(bg).fg(tone_color(node.tone, ctx.theme));
        emit_styled_text(ctx, state, &line, style, indent, inner_w);
        if !node.children.is_empty() {
            render_tree_nodes(ctx, state, &node.children, depth + 1, indent, inner_w);
        }
    }
}

fn render_list(
    ctx: &mut RenderCtx<'_, '_>,
    state: &mut ViewDrawState<'_>,
    items: &[UiListItem],
    caption: Option<&str>,
    truncated: bool,
    indent: usize,
    inner_w: usize,
) {
    let bg = ctx.theme.code_surface();
    let muted = Style::default().bg(bg).fg(ctx.theme.muted());
    if let Some(cap) = caption {
        emit_styled_text(ctx, state, cap, muted, indent, inner_w);
    }
    for item in items {
        let prefix = match item.checked {
            Some(true) => "[x] ",
            Some(false) => "[ ] ",
            None => "• ",
        };
        let badge = item
            .badge
            .as_deref()
            .map(|b| format!("[{b}] "))
            .unwrap_or_default();
        let line = format!("{prefix}{badge}{}", item.label);
        let style = Style::default().bg(bg).fg(tone_color(item.tone, ctx.theme));
        emit_styled_text(ctx, state, &line, style, indent, inner_w);
        if let Some(detail) = &item.detail
            && !detail.is_empty()
        {
            emit_styled_text(
                ctx,
                state,
                detail,
                muted,
                indent + 2,
                inner_w.saturating_sub(2).max(1),
            );
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use graticule_canvas::{CellGrid, Damage, Rect};
    use nuo_protocol::{UiTab, UiTerminalLine};

    fn render_to_lines_and_regions(view: &UiView, width: u16, height: u16) -> (Vec<String>, usize) {
        let area = Rect::new(0, 0, width, height);
        let mut grid = CellGrid::new(width, height);
        let mut damage = Damage::new(height);
        let mut frame = graticule_canvas::Frame::new(&mut grid, &mut damage);
        let theme = Theme::default();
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
            &theme,
            &mut layout_map,
            &mut skip_rows,
            &mut y,
            &mut content_lines,
            &mut wrap,
            &time_format,
        );
        draw_ui_view_content(
            &mut ctx,
            0,
            1,
            view,
            &selection,
            2,
            (width as usize).saturating_sub(2),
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
        (lines, layout_map.regions().len())
    }

    #[test]
    fn tui_renders_table_code_diff_terminal_tree_list_with_selection_regions_and_fallback() {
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
                        exit: Some(0),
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
                    UiNode::Unknown,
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
        assert!(joined.contains("exit 0"));
        assert!(joined.contains("lib.rs"));
        assert!(joined.contains("[x] item"));
        assert!(joined.contains("[Tab1]"));
        assert!(joined.contains("fallback body"));
        assert!(
            region_count > 5,
            "UiView rows must register selectable BlockRegions, got {region_count}"
        );
    }
}

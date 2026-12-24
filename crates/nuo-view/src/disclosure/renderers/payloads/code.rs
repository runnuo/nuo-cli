//! Source code with syntax highlighting and a line-number gutter.
use graticule_canvas::{Color, Line, Span, Style};

use crate::disclosure::renderers::base::{RenderCtx, nonempty_wrapped};
use crate::model::selection::SelectionState;
use crate::text_layout::{
    CodeGutterParams, WrappedLine, block_selection_range, code_gutter_line,
    code_gutter_line_syntax, line_selection, padded_tail, wrap_text,
};
use nuo_ui_primitives::design::{CODE_BAND_GUTTER_GAP, CODE_BAND_GUTTER_MIN_WIDTH};

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_code_content(
    ctx: &mut RenderCtx<'_, '_>,
    mi: usize,
    block_idx: usize,
    content: &str,
    source_offset: usize,
    start_line: usize,
    language: Option<&str>,
    syntax_lang: nuo_ui_primitives::syntax::Language,
    selection: &SelectionState,
    indent: usize,
    inner_w: usize,
) {
    let code_bg = ctx.theme.code_surface();
    let mut logical_lines: Vec<(usize, &str)> = Vec::new();
    let mut offset = source_offset;
    for line in content.split('\n') {
        logical_lines.push((offset, line));
        offset += line.len() + 1;
    }
    // `0` (unknown) is indistinguishable from `1` for gutter purposes: both
    // render the first row as line 1. Normalize once so the math below is
    // uniform.
    let first_line = start_line.max(1);
    let last_line = first_line.saturating_add(logical_lines.len().saturating_sub(1));
    let gutter_width = last_line.to_string().len().max(CODE_BAND_GUTTER_MIN_WIDTH);
    let left_indent = indent;
    let gutter_gap = CODE_BAND_GUTTER_GAP;
    let gutter_indent = left_indent + 1 /* space */ + gutter_width + gutter_gap;
    let wrap_width = inner_w.saturating_sub(1 + gutter_width + gutter_gap).max(1);
    let sel_range = block_selection_range(selection, mi, block_idx);

    // Subtle language tag on its own dim line above the gutter — mirrors the
    // markdown `Block::Code` band so both block origins share one code-block
    // design.
    if let Some(lang) = language.filter(|l| !l.is_empty()) {
        let pad = Style::default().bg(code_bg);
        let used = left_indent + 1 + lang.len();
        let line = Line::from(vec![
            Span::styled(" ".repeat(left_indent), pad),
            Span::styled(" ", pad),
            Span::styled(
                lang.to_string(),
                Style::default().bg(code_bg).fg(ctx.theme.dim()),
            ),
            Span::styled(padded_tail(ctx.full_width, used), pad),
        ]);
        ctx.paint(line);
    }

    let parsed_lang = syntax_lang;

    for (line_idx, (line_start_byte, logical_line)) in logical_lines.iter().enumerate() {
        let wrapped = nonempty_wrapped(wrap_text(logical_line, wrap_width));
        let syntax_spans = if parsed_lang != nuo_ui_primitives::syntax::Language::Plain {
            nuo_ui_primitives::syntax::tokenize_line(logical_line, parsed_lang)
        } else {
            Vec::new()
        };

        for (wrap_idx, wl) in wrapped.iter().enumerate() {
            let gutter = if wrap_idx == 0 {
                format!(
                    "{:>width$}",
                    first_line.saturating_add(line_idx),
                    width = gutter_width
                )
            } else {
                " ".repeat(gutter_width)
            };

            let block_wl = WrappedLine {
                text: wl.text.clone(),
                start_byte: line_start_byte + wl.start_byte,
                end_byte: line_start_byte + wl.end_byte,
            };

            let line = if parsed_lang == nuo_ui_primitives::syntax::Language::Plain {
                code_gutter_line(CodeGutterParams {
                    left_bar: Color::Reset,
                    left_indent,
                    gutter: &gutter,
                    gutter_gap,
                    code_bg,
                    gutter_fg: ctx.theme.dim(),
                    text: &wl.text,
                    selected: line_selection(sel_range, &block_wl),
                    code_fg: ctx.theme.code_text(),
                    selected_bg: ctx.theme.selected(),
                    full_width: ctx.full_width,
                })
            } else {
                code_gutter_line_syntax(
                    left_indent,
                    &gutter,
                    gutter_gap,
                    code_bg,
                    ctx.theme.dim(),
                    logical_line,
                    &syntax_spans,
                    wl.start_byte,
                    wl.end_byte,
                    line_selection(sel_range, &block_wl),
                    ctx.theme.selected(),
                    ctx.full_width,
                    ctx.theme,
                )
            };
            ctx.paint_text_row(line, mi, block_idx, &block_wl, gutter_indent as u16, &[]);
        }
    }
}

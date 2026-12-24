//! TUI list layouts derive only from item metadata and explicit intents.
//! File references may be grouped but never cause local I/O. URLs are
//! clickable only at the exact, visible HTTP(S) target.

use super::{ViewDrawState, emit_styled_text, tone_color};
use crate::disclosure::renderers::base::RenderCtx;
use crate::disclosure::renderers::payloads::summary::draw_title_band;
use crate::model::layout::LinkHit;
use graticule_canvas::{Modifier, Rect, Style};
use nuo_ui_view::{UiIntent, UiListItem};
use unicode_width::UnicodeWidthStr;

/// A list item may have an arbitrary label. Use a compact file layout
/// only where removing the shared prefix leaves the label intact.
fn file_row(item: &UiListItem) -> Option<(&str, &str)> {
    let Some(UiIntent::OpenFile { path, line }) = &item.intent else {
        return None;
    };
    if path.is_empty() || item.checked.is_some() || item.badge.is_some() {
        return None;
    }
    match line {
        Some(line) => {
            let label = item.label.strip_prefix(path)?.strip_prefix(':')?;
            let suffix = label.strip_prefix(&line.to_string())?;
            (suffix.is_empty() || suffix.starts_with(':')).then_some((path, label))
        }
        None if item.label == *path => {
            let split = path.rfind('/')? + 1;
            (split < path.len()).then(|| path.split_at(split))
        }
        None => None,
    }
}

fn clickable(url: &str) -> bool {
    // Bound the payload copied into the per-visible-row link hit map.
    url.len() <= 4096
        && !url.chars().any(|ch| ch.is_control() || ch.is_whitespace())
        && url
            .strip_prefix("https://")
            .or_else(|| url.strip_prefix("http://"))
            .is_some_and(|rest| !rest.is_empty() && !rest.starts_with('/'))
}

fn emit_url(
    ctx: &mut RenderCtx<'_, '_>,
    state: &mut ViewDrawState<'_>,
    url: &str,
    indent: usize,
    inner_w: usize,
) {
    let first = ctx.layout_map.regions().len();
    let start = state.text.cursor;
    let style = Style::default()
        .fg(ctx.theme.info())
        .add_modifier(Modifier::UNDERLINE);
    emit_styled_text(ctx, state, url, style, indent, inner_w);
    for index in first..ctx.layout_map.regions().len() {
        let region = &ctx.layout_map.regions()[index];
        let available = region.rect.width.saturating_sub(region.prefix_cols);
        let width = region.text.width().min(usize::from(available)) as u16;
        if width > 0 {
            ctx.layout_map.push_link_hit(LinkHit {
                message_idx: state.mi,
                block_idx: state.block_idx,
                range: (start, start + url.len()),
                url: url.to_owned(),
                rect: Rect::new(
                    region.rect.x.saturating_add(region.prefix_cols),
                    region.rect.y,
                    width,
                    1,
                ),
            });
        }
    }
}

pub(super) fn render_list(
    ctx: &mut RenderCtx<'_, '_>,
    state: &mut ViewDrawState<'_>,
    items: &[UiListItem],
    caption: Option<&str>,
    truncated: bool,
    indent: usize,
    inner_w: usize,
) {
    let muted = Style::default().fg(ctx.theme.muted());
    if let Some(cap) = caption {
        emit_styled_text(ctx, state, cap, muted, indent, inner_w);
    }
    if items.is_empty() {
        emit_styled_text(ctx, state, "[no entries]", muted, indent, inner_w);
    }
    let detail_w = inner_w.saturating_sub(2).max(1);
    let mut current_group = None;
    for (idx, item) in items.iter().enumerate() {
        let mut detail = item.detail.as_deref();
        let style = Style::default().fg(tone_color(item.tone, ctx.theme));
        if let Some((group, label)) = file_row(item) {
            if current_group != Some(group) {
                current_group = Some(group);
                let band_bg = ctx.theme.match_title_surface();
                let title_style = Style::default()
                    .bg(band_bg)
                    .fg(ctx.theme.heading())
                    .add_modifier(Modifier::BOLD);
                draw_title_band(
                    ctx,
                    state.mi,
                    state.block_idx,
                    indent,
                    group,
                    state.text.push(group),
                    title_style,
                    band_bg,
                    state.sel_range,
                );
            }
            emit_styled_text(ctx, state, label, style, indent + 2, detail_w);
        } else {
            current_group = None;
            let rank;
            let prefix = match item.checked {
                None if state.numbered => {
                    rank = format!("{}.", idx + 1);
                    &rank
                }
                Some(true) => "[x]",
                Some(false) => "[ ]",
                None => ctx.theme.glyphs.bullet,
            };
            let badge = item
                .badge
                .as_deref()
                .map(|b| format!("[{b}] "))
                .unwrap_or_default();
            let url_only = matches!(&item.intent,
                Some(UiIntent::OpenUrl { url }) if item.label == *url && clickable(url));
            if state.numbered || !url_only || item.checked.is_some() || !badge.is_empty() {
                let label = if url_only { "" } else { item.label.as_str() };
                let line = format!("{prefix} {badge}{label}");
                emit_styled_text(ctx, state, &line, style, indent, inner_w);
            }
            match &item.intent {
                Some(UiIntent::OpenUrl { url }) if clickable(url) => {
                    // Some producers also put the target on the first detail
                    // line for text-only clients. Render that line only once.
                    if let Some(rest) = detail.and_then(|d| d.strip_prefix(url)) {
                        if rest.is_empty() {
                            detail = None;
                        } else if let Some(body) = rest.strip_prefix('\n') {
                            detail = Some(body);
                        }
                    }
                    if url_only {
                        emit_url(ctx, state, url, indent, inner_w);
                    } else {
                        emit_url(ctx, state, url, indent + 2, detail_w);
                    }
                }
                Some(UiIntent::OpenFile { path, line }) => {
                    let target = match line {
                        Some(l) => format!("{path}:{l}"),
                        None => path.clone(),
                    };
                    if !item.label.contains(&target) && !detail.is_some_and(|d| d.contains(&target))
                    {
                        let hint = format!("{} {target}", ctx.theme.glyphs.arrow_right);
                        emit_styled_text(ctx, state, &hint, muted, indent + 2, detail_w);
                    }
                }
                _ => {}
            }
        }
        if let Some(body) = detail.filter(|d| !d.is_empty()) {
            emit_styled_text(ctx, state, body, muted, indent + 2, detail_w);
        }
    }
    if truncated {
        emit_styled_text(
            ctx,
            state,
            "[truncated]",
            Style::default().fg(ctx.theme.warn()),
            indent,
            inner_w,
        );
    }
}

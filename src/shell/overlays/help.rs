//! Vim-style hyperlinked Help manual builder (`*tag*` anchors + `|link|` jumps).
//!
//! Every Help entry point (`F1`, `Alt-h`, Blank Tab, client bar) opens the
//! sovereign Help tab (`SceneKind::Help`). This module builds the complete,
//! cross-linked manual as a pure function of `(PaletteContext, body_width, Theme)`:
//!
//! - Hand-authored guide chapters explain Nuo's browser tab model, Blank Tab,
//!   conversations, focus planes, agents & rooms, dashboard, settings, and tools;
//! - Live-projected reference sections (`*keybindings*` and `*slash-commands*`)
//!   read directly from [`crate::shell::keymap::COMMAND_REGISTRY`],
//!   [`crate::shell::palette::verbs`], and [`crate::shell::slash_catalog`] so
//!   user remaps and new commands are always reflected verbatim without drift;
//! - Inline Vim-style markup (`*anchor*` definitions, `|target|` hyperlinks,
//!   and `` `code` `` spans) produces exact per-link screen column spans and a
//!   complete tag index so keyboard (`Tab` / `Enter` / `Ctrl-]` / `Ctrl-o`) and
//!   mouse clicks share one source of truth.
//!
//! Typography follows `docs/reference/tui/visual-language.md`: zero leading
//! indent beyond explicit list structure, measured key columns, two-column peer
//! gaps (`JOIN_ENUMERATE_COLS`), and zero middle-dot glyphs (`U+00B7` is banned).

use std::collections::HashMap;

use graticule::{Line, Modifier, Span, Style};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::shell::keymap::{Binding, CommandId, Key, all_commands};
use crate::shell::palette::PaletteContext;
use crate::shell::palette::verbs::{Verb, dialog_verbs, scene_verbs};
use crate::shell::render::Theme;
use crate::shell::surfaces::{DialogKind, SceneKind};
use nuo_ui_primitives::design::JOIN_ENUMERATE_COLS;

/// Minimum key column width so short keycaps (`/`, `y`) keep an even rhythm.
const MIN_KEY_COL_WIDTH: usize = 10;

/// One interactive `|tag|` hyperlink inside a rendered [`HelpDocument`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HelpLink {
    /// Flat 0-based index inside [`HelpDocument::links`].
    pub index: usize,
    /// Document line index inside [`HelpDocument::lines`].
    pub line: usize,
    /// Inclusive starting column inside the Help body (relative to `body.x`).
    pub col_start: u16,
    /// Exclusive ending column inside the Help body (relative to `body.x`).
    pub col_end: u16,
    /// Target anchor name (without enclosing `|`).
    pub target: String,
}

/// Pure, width-laid-out Vim-style help manual ready for rendering and hit-testing.
#[derive(Debug, Clone, Default)]
pub(crate) struct HelpDocument {
    /// Styled lines ready to paint into the Help body.
    pub lines: Vec<Line<'static>>,
    /// Plain-text mirror of `lines`, used for case-insensitive `/` search.
    pub plain_lines: Vec<String>,
    /// All clickable / keyboard-focusable `|tag|` links in reading order.
    pub links: Vec<HelpLink>,
    /// Map from `*tag*` anchor name to target line index.
    pub tags: HashMap<String, usize>,
    /// Ordered section anchors `(line_idx, tag_name)` for live SceneBar tracking.
    pub section_anchors: Vec<(usize, String)>,
}

impl HelpDocument {
    /// Find every line index containing `query` (case-insensitive).
    pub(crate) fn search_lines(&self, query: &str) -> Vec<usize> {
        let needle = query.trim().to_lowercase();
        if needle.is_empty() {
            return Vec::new();
        }
        self.plain_lines
            .iter()
            .enumerate()
            .filter_map(|(idx, line)| line.to_lowercase().contains(&needle).then_some(idx))
            .collect()
    }
}

/// Visual interaction state passed into [`build_help_document`] so focused and
/// hovered hyperlinks paint with distinct emphasis.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct HelpVisualState<'a> {
    pub focused_link: Option<usize>,
    pub hover_link: Option<usize>,
    pub search_query: &'a str,
}

/// Inline markup token parsed from a Vim-help line.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Text(String),
    /// `*tag*` anchor definition.
    Tag(String),
    /// `|tag|` jumpable hyperlink.
    Link(String),
    /// `` `code` `` keycap / command highlight.
    Code(String),
}

fn parse_markup(raw: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut buf = String::new();
    let chars: Vec<char> = raw.chars().collect();
    let mut i = 0;

    let flush = |buf: &mut String, tokens: &mut Vec<Token>| {
        if !buf.is_empty() {
            tokens.push(Token::Text(std::mem::take(buf)));
        }
    };

    while i < chars.len() {
        let ch = chars[i];
        if matches!(ch, '|' | '*' | '`')
            && let Some(close_rel) = chars[i + 1..].iter().position(|&c| c == ch)
        {
            let close = i + 1 + close_rel;
            let inner: String = chars[i + 1..close].iter().collect();
            let valid = match ch {
                '|' | '*' => {
                    !inner.is_empty()
                        && !inner.chars().any(char::is_whitespace)
                        && inner
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
                }
                '`' => !inner.is_empty(),
                _ => false,
            };
            if valid {
                flush(&mut buf, &mut tokens);
                match ch {
                    '|' => tokens.push(Token::Link(inner)),
                    '*' => tokens.push(Token::Tag(inner)),
                    '`' => tokens.push(Token::Code(inner)),
                    _ => {}
                }
                i = close + 1;
                continue;
            }
        }
        buf.push(ch);
        i += 1;
    }
    flush(&mut buf, &mut tokens);
    tokens
}

struct DocBuilder<'a> {
    width: usize,
    theme: &'a Theme,
    visual: HelpVisualState<'a>,
    doc: HelpDocument,
}

impl<'a> DocBuilder<'a> {
    fn new(width: usize, theme: &'a Theme, visual: HelpVisualState<'a>) -> Self {
        Self {
            width: width.max(20),
            theme,
            visual,
            doc: HelpDocument::default(),
        }
    }

    fn blank(&mut self) {
        self.doc.lines.push(Line::from(""));
        self.doc.plain_lines.push(String::new());
    }

    fn rule(&mut self) {
        let glyph = if self.theme.glyphs.border_h == "-" {
            "-"
        } else {
            "─"
        };
        let text = glyph.repeat(self.width);
        self.doc.lines.push(Line::from(Span::styled(
            text.clone(),
            Style::default().fg(self.theme.dim()),
        )));
        self.doc.plain_lines.push(text);
    }

    /// Push a major section heading with one or more right-aligned `*tag*`
    /// anchors, matching Vim `:help`'s visual cadence.
    fn section_heading(&mut self, title: &str, tags: &[&str]) {
        if !self.doc.lines.is_empty() {
            self.blank();
            self.rule();
        }
        let line_idx = self.doc.lines.len();
        for &tag in tags {
            self.doc.tags.entry(tag.to_string()).or_insert(line_idx);
        }
        if let Some(&primary) = tags.first() {
            self.doc
                .section_anchors
                .push((line_idx, primary.to_string()));
        }

        let tag_str = tags
            .iter()
            .map(|t| format!("*{t}*"))
            .collect::<Vec<_>>()
            .join("  ");
        let title_style = Style::default()
            .fg(self.theme.heading())
            .add_modifier(Modifier::BOLD);
        let tag_style = Style::default().fg(self.theme.brand());

        let title_w = title.width();
        let tag_w = tag_str.width();
        let min_gap = JOIN_ENUMERATE_COLS;
        if title_w + min_gap + tag_w <= self.width {
            let pad = self.width - title_w - tag_w;
            let plain = format!("{title}{}{tag_str}", " ".repeat(pad));
            self.doc.lines.push(Line::from(vec![
                Span::styled(title.to_string(), title_style),
                Span::raw(" ".repeat(pad)),
                Span::styled(tag_str, tag_style),
            ]));
            self.doc.plain_lines.push(plain);
        } else {
            // Narrow terminal: put heading and tags on consecutive lines so
            // neither clips.
            let fitted_title = fit_cols(title, self.width);
            self.doc
                .lines
                .push(Line::from(Span::styled(fitted_title.clone(), title_style)));
            self.doc.plain_lines.push(fitted_title);
            if !tag_str.is_empty() {
                let fitted_tag = fit_cols(&tag_str, self.width);
                self.doc
                    .lines
                    .push(Line::from(Span::styled(fitted_tag.clone(), tag_style)));
                self.doc.plain_lines.push(fitted_tag);
            }
        }
    }

    /// Push a subheading with a `*tag*` anchor.
    fn subheading(&mut self, title: &str, tag: &str) {
        if !self.doc.lines.is_empty() {
            self.blank();
        }
        let line_idx = self.doc.lines.len();
        self.doc.tags.entry(tag.to_string()).or_insert(line_idx);
        self.doc.section_anchors.push((line_idx, tag.to_string()));

        let tag_str = format!("*{tag}*");
        let title_style = Style::default()
            .fg(self.theme.fg())
            .add_modifier(Modifier::BOLD);
        let tag_style = Style::default().fg(self.theme.muted());

        let title_w = title.width();
        let tag_w = tag_str.width();
        if title_w + JOIN_ENUMERATE_COLS + tag_w <= self.width {
            let pad = self.width - title_w - tag_w;
            let plain = format!("{title}{}{tag_str}", " ".repeat(pad));
            self.doc.lines.push(Line::from(vec![
                Span::styled(title.to_string(), title_style),
                Span::raw(" ".repeat(pad)),
                Span::styled(tag_str, tag_style),
            ]));
            self.doc.plain_lines.push(plain);
        } else {
            let fitted = fit_cols(&format!("{title}  {tag_str}"), self.width);
            self.doc
                .lines
                .push(Line::from(Span::styled(fitted.clone(), title_style)));
            self.doc.plain_lines.push(fitted);
        }
    }

    /// Push a paragraph with Vim inline markup (`*tag*`, `|link|`, `` `code` ``),
    /// word-wrapped to `self.width` with `cont_indent` on continuation lines.
    fn rich_line(&mut self, raw: &str, cont_indent: usize) {
        let tokens = parse_markup(raw);
        let mut pieces: Vec<WrapPiece> = Vec::new();
        for tok in tokens {
            match tok {
                Token::Text(s) => {
                    // Split into whitespace and non-whitespace runs so wrapping
                    // breaks at word boundaries without splitting links/code.
                    let mut cur = String::new();
                    let mut cur_ws = None;
                    for ch in s.chars() {
                        let is_ws = ch.is_whitespace();
                        if cur_ws == Some(is_ws) {
                            cur.push(ch);
                        } else {
                            if !cur.is_empty() {
                                pieces.push(WrapPiece::Text(std::mem::take(&mut cur)));
                            }
                            cur.push(ch);
                            cur_ws = Some(is_ws);
                        }
                    }
                    if !cur.is_empty() {
                        pieces.push(WrapPiece::Text(cur));
                    }
                }
                Token::Tag(tag) => pieces.push(WrapPiece::Tag(tag)),
                Token::Link(target) => pieces.push(WrapPiece::Link(target)),
                Token::Code(code) => pieces.push(WrapPiece::Code(code)),
            }
        }

        let mut rows: Vec<Vec<WrapPiece>> = vec![Vec::new()];
        let mut col = 0usize;
        let indent = cont_indent.min(self.width.saturating_sub(8));

        for piece in pieces {
            let w = piece.display_width();
            let is_ws = piece.is_whitespace();
            if col > 0 && col + w > self.width && !is_ws {
                rows.push(Vec::new());
                col = 0;
                if indent > 0 {
                    if let Some(r) = rows.last_mut() {
                        r.push(WrapPiece::Text(" ".repeat(indent)));
                    }
                    col = indent;
                }
            }
            if col == 0 && is_ws && rows.len() > 1 {
                continue;
            }
            if let Some(row) = rows.last_mut() {
                row.push(piece);
            }
            col += w;
        }

        for row in rows {
            self.emit_row(row);
        }
    }

    fn emit_row(&mut self, row: Vec<WrapPiece>) {
        let line_idx = self.doc.lines.len();
        let mut spans: Vec<Span<'static>> = Vec::new();
        let mut plain = String::new();
        let mut col = 0usize;

        let text_style = Style::default().fg(self.theme.fg());
        let tag_style = Style::default().fg(self.theme.brand());
        let code_style = Style::default()
            .fg(self.theme.keycap_accent())
            .add_modifier(Modifier::BOLD);

        for piece in row {
            if col >= self.width {
                break;
            }
            let remaining = self.width - col;
            match piece {
                WrapPiece::Text(text) => {
                    let clipped = clip_cols(&text, remaining);
                    col += clipped.width();
                    plain.push_str(&clipped);
                    spans.push(Span::styled(clipped, text_style));
                }
                WrapPiece::Code(code) => {
                    let clipped = clip_cols(&code, remaining);
                    col += clipped.width();
                    plain.push_str(&clipped);
                    spans.push(Span::styled(clipped, code_style));
                }
                WrapPiece::Tag(tag) => {
                    self.doc.tags.entry(tag.clone()).or_insert(line_idx);
                    let rendered = clip_cols(&format!("*{tag}*"), remaining);
                    col += rendered.width();
                    plain.push_str(&rendered);
                    spans.push(Span::styled(rendered, tag_style));
                }
                WrapPiece::Link(target) => {
                    let rendered = clip_cols(&format!("|{target}|"), remaining);
                    let w = rendered.width();
                    if w == 0 {
                        continue;
                    }
                    let link_idx = self.doc.links.len();
                    let col_start = col as u16;
                    let col_end = (col + w) as u16;
                    self.doc.links.push(HelpLink {
                        index: link_idx,
                        line: line_idx,
                        col_start,
                        col_end,
                        target: target.clone(),
                    });

                    let is_focused = self.visual.focused_link == Some(link_idx);
                    let is_hovered = self.visual.hover_link == Some(link_idx) && !is_focused;
                    let chromatic = self.theme.elevation.is_chromatic();

                    let (pipe_style, label_style) = if is_focused {
                        if chromatic {
                            let bg = self.theme.selected_bg;
                            (
                                Style::default().bg(bg).fg(self.theme.muted()),
                                Style::default()
                                    .bg(bg)
                                    .fg(self.theme.brand())
                                    .add_modifier(Modifier::BOLD | Modifier::UNDERLINE),
                            )
                        } else {
                            let rev =
                                Style::default().add_modifier(Modifier::REVERSE | Modifier::BOLD);
                            (rev, rev.add_modifier(Modifier::UNDERLINE))
                        }
                    } else if is_hovered {
                        if chromatic {
                            let bg = self.theme.tabbar_hover_bg();
                            (
                                Style::default().bg(bg).fg(self.theme.muted()),
                                Style::default()
                                    .bg(bg)
                                    .fg(self.theme.info())
                                    .add_modifier(Modifier::BOLD | Modifier::UNDERLINE),
                            )
                        } else {
                            let s = Style::default().add_modifier(Modifier::BOLD);
                            (s, s.add_modifier(Modifier::UNDERLINE))
                        }
                    } else {
                        (
                            Style::default().fg(self.theme.dim()),
                            Style::default()
                                .fg(self.theme.info())
                                .add_modifier(Modifier::UNDERLINE),
                        )
                    };

                    if rendered.starts_with('|') && rendered.ends_with('|') && rendered.len() >= 2 {
                        let inner = &rendered[1..rendered.len() - 1];
                        spans.push(Span::styled("|", pipe_style));
                        spans.push(Span::styled(inner.to_string(), label_style));
                        spans.push(Span::styled("|", pipe_style));
                    } else {
                        spans.push(Span::styled(rendered.clone(), label_style));
                    }
                    col += w;
                    plain.push_str(&rendered);
                }
            }
        }

        // Highlight search matches subtly when a search query is active.
        let line = if !self.visual.search_query.trim().is_empty()
            && plain
                .to_lowercase()
                .contains(&self.visual.search_query.trim().to_lowercase())
        {
            highlight_search_in_line(
                Line::from(spans),
                self.visual.search_query.trim(),
                self.theme,
            )
        } else {
            Line::from(spans)
        };
        self.doc.lines.push(line);
        self.doc.plain_lines.push(plain);
    }

    /// Push a TOC row: aligned `|target|` link + description.
    fn toc_row(&mut self, target: &str, desc: &str, link_col_w: usize) {
        let token_w = target.width() + 2; // |target|
        let pad = link_col_w.saturating_sub(token_w);
        let raw = format!(
            "  |{target}|{}{}{desc}",
            " ".repeat(pad),
            " ".repeat(JOIN_ENUMERATE_COLS)
        );
        self.rich_line(&raw, 2 + link_col_w + JOIN_ENUMERATE_COLS);
    }

    /// Push a live keybinding row (keycap column + description + optional reason).
    fn keybinding_row(&mut self, row: &HelpRow, key_col_w: usize) {
        let gap = JOIN_ENUMERATE_COLS;
        let budget = self
            .width
            .saturating_sub(key_col_w)
            .saturating_sub(gap)
            .max(1);
        let key_style = Style::default()
            .fg(self.theme.keycap_accent())
            .add_modifier(Modifier::BOLD);
        let desc_style = if row.warn {
            Style::default().fg(self.theme.warn())
        } else {
            self.theme.keycap_label_style()
        };
        let mut text = row.desc.clone();
        if !row.detail.is_empty() && row.detail != row.desc && row.reason.is_none() {
            // Keep descriptions crisp; append cause only when unavailable.
        }
        if let Some(reason) = row.reason {
            text.push_str(" — ");
            text.push_str(reason);
        }
        let fitted_desc = fit_cols(&text, budget);
        let key_padded = format_key_padded(&row.key, key_col_w);
        let plain = format!("{key_padded}{}{fitted_desc}", " ".repeat(gap));
        let line = Line::from(vec![
            Span::styled(key_padded, key_style),
            Span::raw(" ".repeat(gap)),
            Span::styled(fitted_desc, desc_style),
        ]);
        let line = if !self.visual.search_query.trim().is_empty()
            && plain
                .to_lowercase()
                .contains(&self.visual.search_query.trim().to_lowercase())
        {
            highlight_search_in_line(line, self.visual.search_query.trim(), self.theme)
        } else {
            line
        };
        self.doc.lines.push(line);
        self.doc.plain_lines.push(plain);
    }

    fn finish(self) -> HelpDocument {
        self.doc
    }
}

enum WrapPiece {
    Text(String),
    Tag(String),
    Link(String),
    Code(String),
}

impl WrapPiece {
    fn display_width(&self) -> usize {
        match self {
            Self::Text(s) | Self::Code(s) => s.width(),
            Self::Tag(t) | Self::Link(t) => t.width() + 2,
        }
    }

    fn is_whitespace(&self) -> bool {
        matches!(self, Self::Text(s) if s.chars().all(char::is_whitespace))
    }
}

fn clip_cols(text: &str, max_cols: usize) -> String {
    if text.width() <= max_cols {
        return text.to_string();
    }
    let mut out = String::new();
    let mut used = 0usize;
    for ch in text.chars() {
        let w = ch.width().unwrap_or(0);
        if used + w > max_cols {
            break;
        }
        out.push(ch);
        used += w;
    }
    out
}

fn fit_cols(text: &str, budget: usize) -> String {
    if text.width() <= budget {
        return text.to_string();
    }
    if budget <= 1 {
        return "…".repeat(budget.max(1));
    }
    let mut out = String::new();
    let mut used = 0usize;
    for ch in text.chars() {
        let w = ch.width().unwrap_or(0);
        if used + w > budget - 1 {
            break;
        }
        out.push(ch);
        used += w;
    }
    out.push('…');
    out
}

fn format_key_padded(key: &str, col_width: usize) -> String {
    let pad = col_width.saturating_sub(key.width());
    let mut out = String::with_capacity(key.len() + pad);
    out.push_str(key);
    out.extend(std::iter::repeat_n(' ', pad));
    out
}

fn highlight_search_in_line(line: Line<'static>, query: &str, theme: &Theme) -> Line<'static> {
    let needle = query.to_lowercase();
    if needle.is_empty() {
        return line;
    }
    let match_style = if theme.elevation.is_chromatic() {
        Style::default()
            .bg(theme.warn())
            .fg(nuo_ui_primitives::primitives::contrast_fg(theme.warn()))
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().add_modifier(Modifier::REVERSE | Modifier::BOLD)
    };
    let mut out_spans = Vec::with_capacity(line.spans.len() + 2);
    for span in line.spans {
        let text = span.content.as_ref();
        let lower = text.to_lowercase();
        if !lower.contains(&needle) {
            out_spans.push(span);
            continue;
        }
        // Only split cleanly when case-folding preserves byte lengths (ASCII
        // queries); otherwise tint the whole matching span safely.
        if lower.len() != text.len() {
            out_spans.push(Span::styled(span.content, match_style));
            continue;
        }
        let mut cursor = 0usize;
        while let Some(rel) = lower[cursor..].find(&needle) {
            let start = cursor + rel;
            let end = start + needle.len();
            if start > cursor {
                out_spans.push(Span::styled(text[cursor..start].to_string(), span.style));
            }
            out_spans.push(Span::styled(text[start..end].to_string(), match_style));
            cursor = end;
        }
        if cursor < text.len() {
            out_spans.push(Span::styled(text[cursor..].to_string(), span.style));
        }
    }
    Line::from(out_spans)
}

// ------------------------------------------------ live keybinding projection

#[derive(Debug, Clone)]
pub(crate) struct HelpRow {
    pub key: String,
    pub desc: String,
    pub warn: bool,
    pub detail: &'static str,
    pub reason: Option<&'static str>,
}

impl HelpRow {
    fn detailed(
        key: impl Into<String>,
        desc: impl Into<String>,
        detail: &'static str,
        reason: Option<&'static str>,
    ) -> Self {
        Self {
            key: key.into(),
            desc: desc.into(),
            warn: false,
            detail,
            reason,
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct HelpSection {
    pub title: &'static str,
    pub tag: &'static str,
    pub rows: Vec<HelpRow>,
}

fn chord(key: Key) -> Option<String> {
    let shown = key.display();
    (shown != "?").then(|| shown.to_string())
}

fn verb_row(verb: &Verb, ctx: &PaletteContext) -> Option<HelpRow> {
    let key = chord(verb.effective_keycap(ctx)?)?;
    let reason = match verb.requires.check(ctx) {
        crate::shell::keymap::Availability::Unavailable(reason) => Some(reason),
        crate::shell::keymap::Availability::Available => None,
    };
    Some(HelpRow::detailed(key, verb.title, verb.detail, reason))
}

fn is_tab_command(id: CommandId) -> bool {
    matches!(
        id,
        CommandId::CloseTab
            | CommandId::NewThread
            | CommandId::SwitchTab
            | CommandId::TabHistoryBack
            | CommandId::TabHistoryForward
    )
}

fn live_key_sections(ctx: &PaletteContext) -> Vec<HelpSection> {
    let mut tab_rows = Vec::new();
    let mut global_rows = Vec::new();
    for spec in all_commands() {
        let bound = ctx
            .global_keys
            .effective_binding_display(spec.id)
            .or_else(|| spec.bindings.first().copied());
        let Some(key) = bound.and_then(Binding::display) else {
            continue;
        };
        let reason = match (spec.availability)(&ctx.state) {
            crate::shell::keymap::Availability::Unavailable(reason) => Some(reason),
            crate::shell::keymap::Availability::Available => None,
        };
        let row = HelpRow::detailed(key, spec.title(), spec.description, reason);
        if is_tab_command(spec.id) {
            tab_rows.push(row);
        } else {
            global_rows.push(row);
        }
    }

    let collect_scene = |scene: SceneKind| -> Vec<HelpRow> {
        let mut rows = Vec::new();
        for group in scene_verbs(scene) {
            for verb in group.verbs {
                if let Some(row) = verb_row(verb, ctx) {
                    rows.push(row);
                }
            }
        }
        rows
    };

    let mut thread_rows = Vec::new();
    let mut transcript_rows = Vec::new();
    for group in scene_verbs(SceneKind::Thread) {
        for verb in group.verbs {
            if let Some(row) = verb_row(verb, ctx) {
                if group.label == Some("Entry") {
                    transcript_rows.push(row);
                } else {
                    thread_rows.push(row);
                }
            }
        }
    }

    let mut dialog_rows = Vec::new();
    for dialog in DialogKind::ALL {
        for verb in dialog_verbs(dialog) {
            if let Some(mut row) = verb_row(verb, ctx) {
                row.desc = format!("{}  {}", dialog.label(), row.desc);
                dialog_rows.push(row);
            }
        }
    }

    vec![
        HelpSection {
            title: "Tabs",
            tag: "keys-tabs",
            rows: tab_rows,
        },
        HelpSection {
            title: "Global",
            tag: "keys-global",
            rows: global_rows,
        },
        HelpSection {
            title: "Blank Tab",
            tag: "keys-blank",
            rows: collect_scene(SceneKind::Blank),
        },
        HelpSection {
            title: "Thread",
            tag: "keys-thread",
            rows: thread_rows,
        },
        HelpSection {
            title: "Transcript Entry",
            tag: "keys-transcript",
            rows: transcript_rows,
        },
        HelpSection {
            title: "Session Dashboard",
            tag: "keys-dashboard",
            rows: collect_scene(SceneKind::Dashboard),
        },
        HelpSection {
            title: "Settings",
            tag: "keys-settings",
            rows: collect_scene(SceneKind::Settings),
        },
        HelpSection {
            title: "Help Manual",
            tag: "keys-help",
            rows: collect_scene(SceneKind::Help),
        },
        HelpSection {
            title: "Command Log",
            tag: "keys-log",
            rows: collect_scene(SceneKind::CommandLog),
        },
        HelpSection {
            title: "Diff Viewer",
            tag: "keys-diff",
            rows: collect_scene(SceneKind::Diff),
        },
        HelpSection {
            title: "Dialogs",
            tag: "keys-dialogs",
            rows: dialog_rows,
        },
    ]
}

fn effective_global_chord(ctx: &PaletteContext, id: CommandId, fallback: &str) -> String {
    ctx.global_keys
        .effective_binding_display(id)
        .and_then(Binding::display)
        .unwrap_or_else(|| fallback.to_string())
}

// ------------------------------------------------ complete Vim-style manual

/// Build the full, Vim-style hyperlinked Nuo manual for `ctx` and `body_width`.
pub(crate) fn build_help_document(
    ctx: &PaletteContext,
    body_width: usize,
    theme: &Theme,
    visual: HelpVisualState<'_>,
) -> HelpDocument {
    let mut b = DocBuilder::new(body_width, theme, visual);

    let key_new_tab = effective_global_chord(ctx, CommandId::NewThread, "Alt-t");
    let key_close_tab = effective_global_chord(ctx, CommandId::CloseTab, "Alt-w");
    let key_palette = effective_global_chord(ctx, CommandId::CommandPalette, "Alt-k");
    let key_threads = effective_global_chord(ctx, CommandId::OpenSessions, "Alt-s");
    let key_dashboard = effective_global_chord(ctx, CommandId::NavigateDashboard, "Alt-0");
    let key_settings = effective_global_chord(ctx, CommandId::NavigateSettings, "Alt-,");
    let key_help = effective_global_chord(ctx, CommandId::OpenHelp, "F1");
    let key_notices = effective_global_chord(ctx, CommandId::OpenNotices, "Alt-o");
    let key_quit = effective_global_chord(ctx, CommandId::Quit, "Ctrl-c");
    let key_history = ctx
        .surface_keys
        .effective_binding(crate::shell::keymap::SurfaceVerb::OpenHistory)
        .display()
        .to_string();

    // ---- Title & Navigation Header ----
    b.section_heading("NUO REFERENCE MANUAL", &["nuo-help", "help"]);
    b.blank();
    b.rich_line(
        "Follow any `|link|` with `Enter`, `Ctrl-]` or a click. Go back with `Ctrl-o`, `Ctrl-t`, or `Backspace` (see |help-nav|).",
        0,
    );
    b.rich_line(
        "Move between links with `Tab` / `Shift-Tab` (or `h` / `l`). Search anywhere with `/` and step matches with `n` / `N`.",
        0,
    );

    // ---- Table of Contents ----
    b.section_heading("CONTENTS", &["contents"]);
    b.blank();
    let toc: &[(&str, &str)] = &[
        (
            "getting-started",
            "Cold start, Blank Tab and last conversation mode",
        ),
        ("tabs", "Browser tab model, switching, closing and history"),
        (
            "thread",
            "Conversations, composer, streaming, steering and queues",
        ),
        (
            "focus",
            "Peer focus planes (Composer and Transcript inspection)",
        ),
        (
            "agents",
            "Agents, roles, safety posture and multi-agent Rooms",
        ),
        (
            "keybindings",
            "Live keybindings reference (reflects your remaps)",
        ),
        ("slash-commands", "Live slash command catalog"),
        ("dashboard", "Session dashboard and fleet orchestration"),
        ("settings", "Appearance, themes, components and plugins"),
        ("tools", "Tools, permissions, workspace trust and MCP"),
        ("help-nav", "Navigating this Vim-style help manual"),
    ];
    let toc_col_w = toc
        .iter()
        .map(|(tag, _)| tag.width() + 2)
        .max()
        .unwrap_or(16);
    for &(tag, desc) in toc {
        b.toc_row(tag, desc, toc_col_w);
    }

    // ---- 1. Getting Started & Blank Tab ----
    b.section_heading(
        "1. GETTING STARTED & BLANK TAB",
        &["getting-started", "blank-tab"],
    );
    b.blank();
    b.rich_line(
        "Running bare `nuo` opens a browser-style Blank Tab (`new tab`) instead of immediately creating an empty thread. Beneath the wordmark sit four interactive launch options:",
        0,
    );
    b.blank();
    b.rich_line(
        "  `1`  Start conversation — launches a new thread using your last conversation mode (agent, room and posture). If that mode uses a workspace, it binds to the directory where `nuo` was started; unbound modes launch without a workspace. On first launch it defaults to `Developer`.",
        5,
    );
    b.rich_line(
        &format!(
            "  `2`  Threads — opens the saved threads picker (`{key_threads}`) to browse or resume existing conversations."
        ),
        5,
    );
    b.rich_line(
        &format!(
            "  `3`  Settings — opens the full-screen Settings tab (`{key_settings}`), see |settings|."
        ),
        5,
    );
    b.rich_line(
        &format!(
            "  `4`  Help — opens this interactive reference manual (`{key_help}`), see |help-nav|."
        ),
        5,
    );
    b.blank();
    b.rich_line(
        "Use `↑` / `↓` (or `j` / `k`) and `Enter`, press `1`..`4` directly, or click any option. Choosing an option replaces the Blank Tab in place just like navigating in a browser's New Tab.",
        0,
    );
    b.rich_line(
        "Explicit CLI targets (`nuo \"prompt\"`, `nuo -t <id>`, `nuo -n`, `nuo --resume`) skip the Blank Tab and open directly. See also |tabs| and |agents|.",
        0,
    );

    // ---- 2. Tabs ----
    b.section_heading("2. TABS & NAVIGATION", &["tabs"]);
    b.blank();
    b.rich_line(
        &format!(
            "Every workspace in Nuo lives in a Tier 1 tab pill: threads, `dashboard`, `settings`, `help`, and `new tab` (|blank-tab|). Press `{key_new_tab}` or click `+` to open a new Blank Tab."
        ),
        0,
    );
    b.rich_line(
        &format!(
            "Switch tabs with `Alt-1..9` or by clicking a pill. Close a tab with `{key_close_tab}` or the hover `✕` mark; closing the last tab resets to a fresh Blank Tab rather than exiting. Detach the client with `{key_quit}` (threads stay alive on the server)."
        ),
        0,
    );
    b.rich_line(
        "Live thread status is conveyed by title color alone (running shimmer, warning attention, green succeeded, red failed) so pills never shift width. Step through a tab's drill-in stack (`thread`, `subagent`, `log`, `diff`) with `Alt-[` and `Alt-]`. See |keys-tabs| and |dashboard|.",
        0,
    );

    // ---- 3. Thread & Composer ----
    b.section_heading("3. THREAD & COMPOSER", &["thread", "composer"]);
    b.blank();
    b.rich_line(
        "Type a message and press `Enter` to start a round. While a round is running, press `Tab` to toggle between immediate steering and follow-up queuing, or press `Esc` twice to interrupt without losing the thread.",
        0,
    );
    b.rich_line(
        &format!(
            "Type `/` for live slash-command completion (|slash-commands|), `@` for workspace file mentions, `{key_history}` for cross-session prompt history search, and `Ctrl-f` to search inside the current transcript."
        ),
        0,
    );
    b.rich_line(
        "Unsent drafts are automatically parked per thread under `$XDG_STATE_HOME/nuo-cli/drafts/`, surviving tab switches and restarts. Use `F4` to open the diff viewer (|keys-diff|) and `/fork` or `/tree` to branch a conversation. See |focus| and |keys-thread|.",
        0,
    );

    // ---- 4. Focus Planes ----
    b.section_heading("4. PEER FOCUS PLANES", &["focus"]);
    b.blank();
    b.rich_line(
        "A chat scene has two peer focus planes: `Composer` (editing your draft) and `Transcript` (inspecting steps, reasoning, tool cards and notices). Press `Shift-Tab` to cross between them.",
        0,
    );
    b.rich_line(
        "On the Transcript plane, walk entries with `Ctrl-p` / `Ctrl-n` (or `↑` / `↓`), press `Space` to expand or collapse a card, `v` to open a command's full output (|keys-log|), `y` to copy an entry, and `Y` to copy a full diagnostic record. Printable keys never leak into the composer while inspecting. See |keys-transcript| and |thread|.",
        0,
    );

    // ---- 5. Agents & Multi-Agent Rooms ----
    b.section_heading("5. AGENTS, POSTURE & ROOMS", &["agents", "rooms"]);
    b.blank();
    b.rich_line(
        "Each thread is staffed by an agent (`developer` by default, or any installed role plugin via `/agent <id>` or `nuo --role <id>`). The Thread SceneBar shows only non-default safety deviations: `auto` (auto-approve tool calls via `/auto-approve on`) and `open` (unconfined file tools via `/confinement off`).",
        0,
    );
    b.rich_line(
        "Create a multi-agent group chat Room with `/room create <agent1> <agent2> [--name <title>] [--mode round-robin|mention-only]`. Mention `@agent` or `@all` to address speakers; `/room close` returns to single-agent mode.",
        0,
    );
    b.rich_line(
        "Nuo records your latest conversation mode (agent, room, safety posture, and whether it bound a workspace) so Option `1` on any |blank-tab| starts right back in that setup. See |slash-commands|.",
        0,
    );

    // ---- 6. Live Keybindings Reference ----
    b.section_heading("6. KEYBINDINGS REFERENCE", &["keybindings"]);
    b.blank();
    b.rich_line(
        "Live projection of your active keymap (including `[keybindings]` overrides in `terminal.toml`). Jump directly to a group:",
        0,
    );
    b.rich_line(
        "  |keys-tabs|  |keys-global|  |keys-blank|  |keys-thread|  |keys-transcript|  |keys-dashboard|  |keys-settings|  |keys-help|  |keys-log|  |keys-diff|  |keys-dialogs|",
        2,
    );

    let sections = live_key_sections(ctx);
    let key_col_w = sections
        .iter()
        .flat_map(|s| s.rows.iter())
        .map(|r| r.key.width())
        .max()
        .unwrap_or(0)
        .max(MIN_KEY_COL_WIDTH);

    for section in &sections {
        if section.rows.is_empty() {
            continue;
        }
        b.subheading(section.title, section.tag);
        for row in &section.rows {
            b.keybinding_row(row, key_col_w);
        }
    }

    // ---- 7. Live Slash Commands ----
    b.section_heading("7. SLASH COMMANDS", &["slash-commands"]);
    b.blank();
    b.rich_line(
        "Canonical slash commands accepted in the thread composer (projected live from the command catalog). Related: |thread|, |agents|, |tools|.",
        0,
    );
    b.blank();
    let canonical: Vec<_> = crate::shell::slash_catalog::all()
        .iter()
        .filter(|entry| entry.canonical && !entry.spelling.is_empty())
        .collect();
    let slash_col_w = canonical
        .iter()
        .map(|entry| entry.spelling.width())
        .max()
        .unwrap_or(0)
        .max(MIN_KEY_COL_WIDTH);
    for entry in canonical {
        let row = HelpRow::detailed(entry.spelling, entry.summary, "", None);
        b.keybinding_row(&row, slash_col_w);
    }

    // ---- 8. Dashboard ----
    b.section_heading("8. SESSION DASHBOARD", &["dashboard"]);
    b.blank();
    b.rich_line(
        &format!(
            "Press `{key_dashboard}` to open the fleet dashboard. Inspect all running, waiting, and idle threads across projects, press `Enter` to preview, `a` to attach in a tab, `p` to prompt, `n` to spawn a new session, `i` to interrupt, `s` to suspend, `k` twice to kill, or `u` to toggle model usage analytics. See |keys-dashboard| and |tabs|."
        ),
        0,
    );

    // ---- 9. Settings ----
    b.section_heading("9. SETTINGS & THEMES", &["settings"]);
    b.blank();
    b.rich_line(
        &format!(
            "Press `{key_settings}` (or Option `3` on |blank-tab|) to open Settings. Configure color schemes and custom theme files (`$XDG_CONFIG_HOME/nuo-cli/themes/`), default disclosure expansion for Thoughts and tool cards, and installed server plugin pages. See |keys-settings|."
        ),
        0,
    );

    // ---- 10. Tools, Permissions, Trust & MCP ----
    b.section_heading("10. TOOLS, PERMISSIONS, TRUST & MCP", &["tools"]);
    b.blank();
    b.rich_line(
        &format!(
            "Use the command palette (`{key_palette}`) or slash commands (|slash-commands|) to manage per-thread tools (`/tools`), MCP servers, workspace skills, always-allow permissions (`/permissions`), workspace asset trust, context plan (`/context`), thread stats (`/stats`), traces (`/trace`), and client notices (`{key_notices}`). See |keys-dialogs|."
        ),
        0,
    );

    // ---- 11. Navigating This Help Manual ----
    b.section_heading("11. NAVIGATING THIS HELP MANUAL", &["help-nav"]);
    b.blank();
    b.rich_line("Vim-style hyperlink & reading controls:", 0);
    b.blank();
    let nav_rows = [
        ("Tab / l / →", "Focus next hyperlink"),
        ("Shift-Tab / h / ←", "Focus previous hyperlink"),
        (
            "Enter / Ctrl-] / click",
            "Follow focused |link| to its *tag*",
        ),
        ("Ctrl-o / Ctrl-t / Bksp", "Jump back in tag history"),
        ("Alt-[ / Alt-] / ]", "Step back / forward in jump history"),
        ("↑↓ / j / k", "Scroll line by line"),
        ("PgUp / PgDn / Ctrl-u/d", "Scroll by page"),
        ("Home / End / g / G", "Jump to top (*nuo-help*) or bottom"),
        (
            "/ <text>",
            "Search across the manual (n / N next / prev match)",
        ),
        ("q / Esc", "Clear search, or close the Help tab"),
    ];
    let nav_col_w = nav_rows
        .iter()
        .map(|(k, _)| k.width())
        .max()
        .unwrap_or(MIN_KEY_COL_WIDTH);
    for (k, desc) in nav_rows {
        let row = HelpRow::detailed(k, desc, "", None);
        b.keybinding_row(&row, nav_col_w);
    }
    b.blank();
    b.rich_line("Return to top: |nuo-help|  or  |contents|.", 0);

    b.finish()
}

#[cfg(test)]
mod tests;

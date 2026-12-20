//! Client-side presentation adapter for server-owned composer completion.
//!
//! Matching, intent steering, project scanning, and path resolution happen in
//! Nuo. The TUI only requests results, translates wire offsets into Rust byte
//! offsets, and renders/applies the returned edits.
use crate::shell::App;
use crate::shell::composer::composer_text_width;
use crate::shell::composer_grid::TextGrid;
use nuo_ui_primitives::design::COMPOSER_PROMPT_PREFIX_COLS;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandDoc {
    pub name: String,
    /// The single prose introduction (contract has exactly one field).
    pub summary: String,
    pub usage: Vec<String>,
    pub category: Option<String>,
    /// First-token verbs (`/schedule list` → `list`) with their own
    /// introductions; rendered after the parent's usage block.
    pub subcommands: Vec<(String, String)>,
}

impl CommandDoc {
    pub fn from_spec(spec: &nuo_protocol::CommandSpec) -> Self {
        Self {
            name: spec.name.clone(),
            summary: spec.summary.clone(),
            usage: spec.usage.clone(),
            category: spec.category.clone(),
            subcommands: spec
                .subcommands
                .iter()
                .map(|sub| (sub.name.clone(), sub.summary.clone()))
                .collect(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CompletionKind {
    #[default]
    None,
    Slash,
    Path,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum CompletionItemKind {
    #[default]
    Slash,
    SlashAlias,
    IntentSuggestion {
        matched_intent: String,
        reason: String,
    },
    PathFile,
    PathDir,
    PathExplicit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Completion {
    pub label: String,
    pub description: String,
    pub insert_text: String,
    pub replace_start: usize,
    pub replace_end: usize,
    pub kind: CompletionItemKind,
    /// Canonical command when this row is an alias (`/yolo` → `/unattended`).
    /// Drives the distinct row rendering; the accepted edit already commits
    /// the canonical spelling via `insert_text`.
    pub alias_of: Option<String>,
    pub doc: Option<CommandDoc>,
}

impl Completion {
    pub fn whole_input(label: &str, description: &str, input_len: usize) -> Self {
        Self {
            label: label.to_string(),
            description: description.to_string(),
            insert_text: label.to_string(),
            replace_start: 0,
            replace_end: input_len,
            kind: CompletionItemKind::Slash,
            alias_of: None,
            doc: None,
        }
    }

    fn from_backend(input: &str, item: &nuo_protocol::InputCompletion) -> Option<Self> {
        let replace_start = char_to_byte(input, item.replace_start)?;
        let replace_end = char_to_byte(input, item.replace_end)?;
        if replace_start > replace_end {
            return None;
        }
        let kind = match item.kind {
            nuo_protocol::InputCompletionKind::Slash => CompletionItemKind::Slash,
            nuo_protocol::InputCompletionKind::SlashAlias => CompletionItemKind::SlashAlias,
            nuo_protocol::InputCompletionKind::Intent => CompletionItemKind::IntentSuggestion {
                matched_intent: String::new(),
                reason: item.description.clone(),
            },
            nuo_protocol::InputCompletionKind::PathFile => CompletionItemKind::PathFile,
            nuo_protocol::InputCompletionKind::PathDir => CompletionItemKind::PathDir,
            nuo_protocol::InputCompletionKind::PathExplicit => CompletionItemKind::PathExplicit,
        };
        Some(Self {
            label: item.label.clone(),
            description: item.description.clone(),
            insert_text: item.insert_text.clone(),
            replace_start,
            replace_end,
            kind,
            alias_of: item.alias_of.clone(),
            doc: item.command.as_ref().map(CommandDoc::from_spec),
        })
    }
}

fn char_to_byte(input: &str, char_index: usize) -> Option<usize> {
    if char_index == input.chars().count() {
        Some(input.len())
    } else {
        input.char_indices().nth(char_index).map(|(byte, _)| byte)
    }
}

pub fn completion_anchor(
    input: &str,
    byte_cursor: usize,
    input_rect: graticule::Rect,
    input_scroll: usize,
    kind: CompletionKind,
) -> graticule::Rect {
    let text_width = composer_text_width(input_rect.width as usize);
    let trigger_byte = match kind {
        CompletionKind::Path => mention_range_at(input, byte_cursor)
            .map(|(start, _)| start)
            .unwrap_or(0),
        _ => 0,
    };
    // The popup anchors to the trigger token's grid cell, so its leading edge
    // follows the token across a wrap seam instead of sticking to the end of
    // the previous row.
    let (row, col) = TextGrid::new(input, text_width).cell(trigger_byte);
    let x = input_rect.x + COMPOSER_PROMPT_PREFIX_COLS as u16 + col.min(text_width) as u16;

    let visible_rows = (input_rect.height as usize)
        .saturating_sub(nuo_ui_primitives::design::COMPOSER_VERTICAL_CHROME_ROWS as usize)
        .max(1);

    let anchor_y = if row <= input_scroll {
        input_rect.y
    } else {
        let visible_row = (row - input_scroll).min(visible_rows.saturating_sub(1));
        input_rect.y + nuo_ui_primitives::design::COMPOSER_TEXT_ROW_OFFSET + visible_row as u16
    };

    graticule::Rect::new(x, anchor_y, 1, 1)
}

pub fn completion_anchor_x(
    input: &str,
    byte_cursor: usize,
    input_rect: graticule::Rect,
    kind: CompletionKind,
) -> u16 {
    completion_anchor(input, byte_cursor, input_rect, 0, kind).x
}

pub fn resolved_slash_command_len(
    input: &str,
    catalog: &nuo_protocol::CommandCatalog,
) -> Option<usize> {
    if !input.starts_with('/') {
        return None;
    }
    let token = input
        .trim()
        .split_once(char::is_whitespace)
        .map(|(name, _)| name)
        .unwrap_or_else(|| input.trim());
    (token.len() > 1 && catalog.recognizes(token)).then_some(token.len())
}

pub(super) fn mention_range_at(input: &str, cursor_byte: usize) -> Option<(usize, usize)> {
    nuo_protocol::mention::mention_range_at(input, cursor_byte)
}

impl App {
    pub fn completion_kind(&self) -> CompletionKind {
        if self.composer.input.starts_with('/') {
            CompletionKind::Slash
        } else if self.active_mention_range().is_some() {
            CompletionKind::Path
        } else {
            CompletionKind::None
        }
    }

    pub fn completion_trigger_text_present(&self) -> bool {
        match self.completion_kind() {
            CompletionKind::None => false,
            CompletionKind::Slash => {
                !self.composer.input.trim().is_empty() && !self.known_exact_slash_input()
            }
            CompletionKind::Path => true,
        }
    }

    fn known_exact_slash_input(&self) -> bool {
        let Some(first) = self.composer.input.split_whitespace().next() else {
            return false;
        };
        self.composer.input.starts_with('/')
            && self.composer.input.trim() == first
            && self.composer.command_catalog.recognizes(first)
    }

    pub fn anchor_completion_selection(&mut self, completions: &[Completion]) {
        let input_len = self.composer.input.len();
        let exact = completions.iter().any(|item| {
            item.replace_start == 0
                && item.replace_end == input_len
                && item.label == self.composer.input
        });
        let visible = !completions.is_empty() && !exact;
        match (visible, self.composer.suggestion_index) {
            (false, _) => self.composer.suggestion_index = None,
            (true, None) => self.composer.suggestion_index = Some(0),
            (true, Some(index)) => {
                self.composer.suggestion_index = Some(index.min(completions.len() - 1));
            }
        }
    }

    /// Current completions translated into renderer-native byte edits.
    ///
    /// Completion is **one implementation, owned by the server**
    /// (`nuo_server::api::input_completion`). This adapter only translates: the
    /// backend speaks Unicode-scalar offsets over the control plane, the TUI
    /// edits bytes.
    ///
    /// - **Tier 1 (`/` commands)** is *pure* and I/O-free, so it is called
    ///   in-process for zero latency instead of paying a control-plane
    ///   round-trip per keystroke. Calling the server's own function — not a
    ///   copy of it — is what keeps the popup and the dispatcher from drifting
    ///   apart; the previous local vocabulary had already lost
    ///   `/auto`/`/yolo`/`/jail`/`/escape` and still advertised `/delegate`.
    /// - **Tier 2 (`@` mentions)** needs the project scan and the skill
    ///   registry, so it is a request/reply with SWR retention of the last
    ///   answer while the next is in flight.
    pub fn completions(&self) -> Vec<Completion> {
        // Tier 1: synchronous `/` command matching against the server-supplied CommandCatalog.
        if self.composer.input.starts_with('/') {
            let items = complete_slash_items(
                &self.composer.command_catalog,
                &self.composer.input,
                self.byte_cursor(),
            );
            return items
                .iter()
                .filter_map(|item| Completion::from_backend(&self.composer.input, item))
                .collect();
        }

        // Tier 2: Path mentions and dynamic queries from backend (SWR with cache retention)
        let items = if self.composer.completion_response_input.as_deref()
            == Some(self.composer.input.as_str())
            && self.composer.completion_response_cursor == self.wire_cursor()
        {
            self.composer.backend_completions.clone()
        } else if self.active_mention_range().is_some()
            && !self.composer.backend_completions.is_empty()
        {
            // SWR: Retain active backend completions while in-flight
            self.composer.backend_completions.clone()
        } else {
            Vec::new()
        };

        items
            .iter()
            .filter_map(|item| Completion::from_backend(&self.composer.input, item))
            .collect()
    }

    /// Send a completion request when the composer state changed.
    pub fn refresh_backend_completion_request(&mut self) {
        // The wire contract speaks Unicode scalar indices, `App::cursor_position`
        // speaks bytes — normalise once, here, so the request, the echoed
        // response, and the cached-response comparison all agree.
        let cursor = self.wire_cursor();
        let state = (self.composer.input.clone(), cursor);
        if self.composer.completion_requested.as_ref() == Some(&state) {
            return;
        }
        self.composer.completion_requested = Some(state.clone());

        // When not inside an active mention, clean up stale backend completions.
        // Slash commands are handled synchronously by Tier 1 with zero latency.
        if !self.composer.input.starts_with('/') && self.active_mention_range().is_none() {
            self.composer.backend_completions.clear();
            self.composer.completion_response_input = None;
            self.composer.completion_response_cursor = 0;
            return;
        }

        // Retain `backend_completions` during typing (SWR).
        // Only bump generation request ID and send request if dynamic path completion is needed.
        if self.active_mention_range().is_some() {
            self.composer.completion_request_id =
                self.composer.completion_request_id.wrapping_add(1);
            self.send_intent(nuo_protocol::AgentRequest::CompleteComposer {
                request_id: self.composer.completion_request_id,
                text: state.0,
                cursor,
            });
        }
    }

    pub fn apply_backend_completions(
        &mut self,
        request_id: u64,
        input: String,
        cursor: usize,
        items: Vec<nuo_protocol::InputCompletion>,
    ) {
        if request_id != self.composer.completion_request_id
            || input != self.composer.input
            || cursor != self.wire_cursor()
        {
            return;
        }
        self.composer.completion_response_input = Some(input);
        self.composer.completion_response_cursor = cursor;
        self.composer.backend_completions = items;
    }

    pub fn active_mention_range(&self) -> Option<(usize, usize)> {
        mention_range_at(&self.composer.input, self.byte_cursor())
    }
}

/// Pure, zero-IO synchronous slash command matcher against the wire-supplied
/// [`nuo_protocol::CommandCatalog`].
fn complete_slash_items(
    catalog: &nuo_protocol::CommandCatalog,
    input: &str,
    cursor_byte: usize,
) -> Vec<nuo_protocol::InputCompletion> {
    use nuo_protocol::{InputCompletion, InputCompletionKind};

    let current = input[..cursor_byte.min(input.len())].to_lowercase();
    let Some(trigger) = current.strip_prefix('/') else {
        return Vec::new();
    };
    let replace_end = input.chars().count();

    if current.contains(char::is_whitespace) {
        let mut tokens = current.split_whitespace();
        let command_name = tokens.next().unwrap_or_default().to_string();
        let Some(spec) = catalog.find(&command_name) else {
            return Vec::new();
        };
        let cursor_in_trailing_space = current.ends_with(char::is_whitespace);
        let token_count = current.split_whitespace().count();
        let matches_second_token = matches!(
            (cursor_in_trailing_space, token_count),
            (true, 1) | (false, 2)
        );
        let trailing = if cursor_in_trailing_space {
            ""
        } else {
            current.split_whitespace().nth(1).unwrap_or("")
        };
        if matches_second_token && !spec.subcommands.is_empty() {
            let typed_parent_len = command_name.len();
            return spec
                .subcommands
                .iter()
                .filter(|sub| sub.name.starts_with(trailing))
                .map(|sub| InputCompletion {
                    label: format!("{command_name} {}", sub.name),
                    description: sub.summary.clone(),
                    insert_text: format!(
                        "{} {}",
                        &input[..typed_parent_len.min(input.len())],
                        sub.name
                    ),
                    replace_start: 0,
                    replace_end,
                    kind: InputCompletionKind::Slash,
                    alias_of: None,
                    command: Some(spec.clone()),
                })
                .collect();
        }
        return Vec::new();
    }

    let mut items = Vec::new();
    for spec in &catalog.commands {
        if spec.name.to_lowercase().starts_with(&current) {
            items.push(InputCompletion {
                label: spec.name.clone(),
                description: spec.summary.clone(),
                insert_text: spec.name.clone(),
                replace_start: 0,
                replace_end,
                kind: InputCompletionKind::Slash,
                alias_of: None,
                command: Some(spec.clone()),
            });
        }
    }
    for alias in &catalog.aliases {
        if !alias.name.to_lowercase().starts_with(&current) {
            continue;
        }
        let target_spec = catalog.find(&alias.target);
        items.push(InputCompletion {
            label: alias.name.clone(),
            description: target_spec
                .map(|s| s.summary.clone())
                .unwrap_or_else(|| alias.target.clone()),
            insert_text: alias.target.clone(),
            replace_start: 0,
            replace_end,
            kind: InputCompletionKind::SlashAlias,
            alias_of: Some(alias.target.clone()),
            command: target_spec.cloned(),
        });
    }
    let trigger_suggestion = catalog
        .suggestions
        .iter()
        .find(|s| s.trigger.eq_ignore_ascii_case(trigger))
        .map(|s| InputCompletion {
            label: s.target.clone(),
            description: s.reason.clone(),
            insert_text: s.target.clone(),
            replace_start: 0,
            replace_end,
            kind: InputCompletionKind::Intent,
            alias_of: None,
            command: catalog.find(&s.target).cloned(),
        });
    let trigger_target = trigger_suggestion.as_ref().map(|i| i.label.clone());
    items.extend(trigger_suggestion);

    if !trigger.is_empty() {
        for spec in &catalog.commands {
            if spec.name.to_lowercase().starts_with(&current)
                || trigger_target.as_deref() == Some(spec.name.as_str())
                || items.iter().any(|i| i.label == spec.name)
            {
                continue;
            }
            if let Some(matched) = spec.intent_keywords.iter().find(|kw| {
                kw.eq_ignore_ascii_case(trigger)
                    || (trigger.len() >= 3 && kw.to_lowercase().starts_with(trigger))
            }) {
                items.push(InputCompletion {
                    label: spec.name.clone(),
                    description: format!("(via '{matched}') {}", spec.summary),
                    insert_text: spec.name.clone(),
                    replace_start: 0,
                    replace_end,
                    kind: InputCompletionKind::Intent,
                    alias_of: None,
                    command: Some(spec.clone()),
                });
            }
        }
    }
    items
}

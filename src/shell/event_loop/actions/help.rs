//! Vim-style hyperlinked Help manual actions (`SceneKind::Help`).
//!
//! Supports full Vim `:help` reading and tag-stack navigation:
//! - `Tab` / `l` / `→` and `Shift-Tab` / `h` / `←` walk `|hyperlink|` focus
//! - `Enter` / `Ctrl-]` (and mouse clicks) follow the focused `|link|` to its
//!   `*tag*` anchor, pushing the previous spot onto `jump_back`
//! - `Ctrl-o` / `Ctrl-t` / `Backspace` / `Alt-[` pop `jump_back`
//! - `]` / `Alt-]` pop `jump_forward`
//! - `j`/`k`/`↑`/`↓`, `PgUp`/`PgDn`, `g`/`G` scroll smoothly
//! - `/` opens live search; `n`/`N` step matches; `Esc`/`q` clear or close

use super::*;
use crate::shell::app::state::{HelpJumpPoint, HelpReferenceState};
use crate::shell::overlays::help::{HelpVisualState, build_help_document};
use crate::shell::palette::PaletteContext;

/// Ensure `state.tags` and `state.links` are populated even if an action runs
/// before the first terminal paint (e.g. in headless unit tests).
pub(crate) fn ensure_help_indexed(app: &mut App) {
    if !app.surfaces.help_reference.tags.is_empty() {
        return;
    }
    let fallback = PaletteContext::default();
    let snapshot = app
        .surfaces
        .help_reference
        .snapshot
        .as_ref()
        .unwrap_or(&fallback);
    let doc = build_help_document(
        snapshot,
        80,
        &app.surfaces.theme,
        HelpVisualState::default(),
    );
    let state = &mut app.surfaces.help_reference;
    state.total_lines = doc.lines.len();
    state.link_count = doc.links.len();
    state.links = doc
        .links
        .iter()
        .map(|l| (l.line, l.target.clone()))
        .collect();
    state.tags = doc.tags;
    state.section_anchors = doc.section_anchors;
    state.search_matches = doc
        .plain_lines
        .iter()
        .enumerate()
        .filter_map(|(i, line)| {
            let needle = state.query.trim().to_lowercase();
            (!needle.is_empty() && line.to_lowercase().contains(&needle)).then_some(i)
        })
        .collect();
    if state.focused_link.is_none() && state.link_count > 0 {
        state.focused_link = Some(0);
    }
}

/// Follow `link_index` in the Help manual, pushing the current location onto
/// the Vim jump-back stack. Returns `true` if a valid target was jumped to.
pub(crate) fn jump_to_help_link(app: &mut App, link_index: usize) -> bool {
    ensure_help_indexed(app);
    let state = &mut app.surfaces.help_reference;
    let Some((_, target)) = state.links.get(link_index).cloned() else {
        return false;
    };
    jump_to_tag(state, &target)
}

/// Jump directly to a named `*tag*` anchor inside the Help manual.
pub(crate) fn jump_to_tag(state: &mut HelpReferenceState, tag: &str) -> bool {
    let Some(&target_line) = state.tags.get(tag) else {
        return false;
    };
    let origin = HelpJumpPoint {
        scroll: state.scroll,
        focused_link: state.focused_link,
        tag: state.section_tag_at_scroll(),
    };
    state.jump_back.push(origin);
    state.jump_forward.clear();
    state.scroll = target_line;
    state.current_tag = tag.to_string();
    // Focus the first link at or after the destination anchor so pressing Enter
    // again follows a link inside the new chapter.
    state.focused_link = state
        .links
        .iter()
        .position(|(line, _)| *line >= target_line)
        .or_else(|| (state.link_count > 0).then_some(0));
    state.follow_focus = false;
    true
}

/// Pop the Vim jump-back stack (`Ctrl-o` / `Ctrl-t` / `Backspace` / `Alt-[`).
pub(crate) fn jump_back(app: &mut App) -> bool {
    let state = &mut app.surfaces.help_reference;
    let Some(prev) = state.jump_back.pop() else {
        return false;
    };
    let current = HelpJumpPoint {
        scroll: state.scroll,
        focused_link: state.focused_link,
        tag: state.section_tag_at_scroll(),
    };
    state.jump_forward.push(current);
    state.scroll = prev.scroll;
    state.focused_link = prev.focused_link;
    state.current_tag = prev.tag;
    state.follow_focus = false;
    true
}

/// Step forward in the Vim jump history (`]` / `Alt-]`).
pub(crate) fn jump_forward(app: &mut App) -> bool {
    let state = &mut app.surfaces.help_reference;
    let Some(next) = state.jump_forward.pop() else {
        return false;
    };
    let current = HelpJumpPoint {
        scroll: state.scroll,
        focused_link: state.focused_link,
        tag: state.section_tag_at_scroll(),
    };
    state.jump_back.push(current);
    state.scroll = next.scroll;
    state.focused_link = next.focused_link;
    state.current_tag = next.tag;
    state.follow_focus = false;
    true
}

fn recompute_search(app: &mut App, jump_first: bool) {
    let fallback = PaletteContext::default();
    let snapshot = app
        .surfaces
        .help_reference
        .snapshot
        .as_ref()
        .unwrap_or(&fallback);
    let doc = build_help_document(
        snapshot,
        80,
        &app.surfaces.theme,
        HelpVisualState::default(),
    );
    let state = &mut app.surfaces.help_reference;
    state.search_matches = doc.search_lines(&state.query);
    state.search_match_idx = 0;
    if jump_first && let Some(&line) = state.search_matches.first() {
        state.scroll = line;
        state.follow_focus = false;
    }
}

/// Route scroll actions (including mouse wheel) into the Help tab.
pub(super) fn apply_help_scroll(app: &mut App, action: &input::InputAction) -> bool {
    let page = app.surfaces.help_reference.body_height.max(1) as usize;
    let state = &mut app.surfaces.help_reference;
    match action {
        input::InputAction::ScrollUp => {
            state.follow_focus = false;
            state.scroll = state.scroll.saturating_sub(1);
        }
        input::InputAction::ScrollDown => {
            state.follow_focus = false;
            state.scroll = state.scroll.saturating_add(1);
        }
        input::InputAction::ScrollPageUp => {
            state.follow_focus = false;
            state.scroll = state.scroll.saturating_sub(page);
        }
        input::InputAction::ScrollPageDown => {
            state.follow_focus = false;
            state.scroll = state.scroll.saturating_add(page);
        }
        input::InputAction::ScrollTop => {
            state.follow_focus = false;
            state.scroll = 0;
            if state.link_count > 0 {
                state.focused_link = Some(0);
            }
        }
        input::InputAction::ScrollBottom => {
            state.follow_focus = false;
            state.scroll = usize::MAX;
        }
        input::InputAction::Wheel { up, .. } => {
            state.follow_focus = false;
            if *up {
                state.scroll = state.scroll.saturating_sub(3);
            } else {
                state.scroll = state.scroll.saturating_add(3);
            }
        }
        _ => return false,
    }
    true
}

/// Handle one Help-scene action. Returns `false` for actions outside the Help
/// manual's own vocabulary.
pub(super) fn handle_help_action(
    app: &mut App,
    action: &input::InputAction,
    runtime: &UiRuntime,
    viewed_session_id: &str,
) -> bool {
    ensure_help_indexed(app);
    match action {
        input::InputAction::HelpLinkNext => {
            let state = &mut app.surfaces.help_reference;
            if state.link_count > 0 {
                state.focused_link = Some(match state.focused_link {
                    Some(idx) => (idx + 1) % state.link_count,
                    None => 0,
                });
                state.follow_focus = true;
            }
        }
        input::InputAction::HelpLinkPrev => {
            let state = &mut app.surfaces.help_reference;
            if state.link_count > 0 {
                state.focused_link = Some(match state.focused_link {
                    Some(0) | None => state.link_count - 1,
                    Some(idx) => idx - 1,
                });
                state.follow_focus = true;
            }
        }
        input::InputAction::HelpFollowLink => {
            if app.surfaces.help_reference.searching {
                app.surfaces.help_reference.searching = false;
                recompute_search(app, true);
            } else if let Some(idx) = app.surfaces.help_reference.focused_link {
                let _ = jump_to_help_link(app, idx);
            }
        }
        input::InputAction::HelpJumpBack => {
            let _ = jump_back(app);
        }
        input::InputAction::HelpJumpForward => {
            let _ = jump_forward(app);
        }
        input::InputAction::HelpSearchOpen => {
            let state = &mut app.surfaces.help_reference;
            state.searching = true;
            state.query.clear();
            state.search_matches.clear();
            state.search_match_idx = 0;
        }
        input::InputAction::HelpSearchChar(c) => {
            app.surfaces.help_reference.query.push(*c);
            app.surfaces.help_reference.searching = true;
            recompute_search(app, true);
        }
        input::InputAction::HelpSearchBackspace => {
            if app.surfaces.help_reference.searching {
                app.surfaces.help_reference.query.pop();
                recompute_search(app, true);
            } else {
                // Outside search mode, Backspace acts as Vim jump-back!
                let _ = jump_back(app);
            }
        }
        input::InputAction::HelpSearchNext => {
            let state = &mut app.surfaces.help_reference;
            if !state.search_matches.is_empty() {
                state.search_match_idx = (state.search_match_idx + 1) % state.search_matches.len();
                state.scroll = state.search_matches[state.search_match_idx];
                state.follow_focus = false;
            }
        }
        input::InputAction::HelpSearchPrev => {
            let state = &mut app.surfaces.help_reference;
            if !state.search_matches.is_empty() {
                state.search_match_idx = if state.search_match_idx == 0 {
                    state.search_matches.len() - 1
                } else {
                    state.search_match_idx - 1
                };
                state.scroll = state.search_matches[state.search_match_idx];
                state.follow_focus = false;
            }
        }
        input::InputAction::TabHistoryBack => {
            return jump_back(app);
        }
        input::InputAction::TabHistoryForward => {
            return jump_forward(app);
        }
        input::InputAction::CloseHelpScene => {
            let state = &mut app.surfaces.help_reference;
            if state.searching {
                state.searching = false;
                state.query.clear();
                state.search_matches.clear();
                state.search_match_idx = 0;
            } else if !state.query.is_empty() {
                state.query.clear();
                state.search_matches.clear();
                state.search_match_idx = 0;
            } else {
                let _ = super::tabs::handle_close_tab(app, runtime, viewed_session_id);
            }
        }
        _ => return false,
    }
    true
}

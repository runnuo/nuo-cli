//! Scrolling and wheel event handlers.
use super::tabs::activate_tab_at_index;
use crate::shell::App;
use crate::shell::event_loop::runtime::UiRuntime;
use crate::shell::input;

/// Whether the scroll keys have a transcript to move.
///
/// Only the chat scenes paint one. The empty desk and the workspace scenes do
/// not, so a scroll key there must be **spent**: falling through to
/// `threads.scroll` would walk the offset of an instance no surface is drawing
/// — invisible while it happens, and wrong the moment that thread's tab returns
/// ( `[INV-HOME-03]`).
fn transcript_plane_present(app: &App) -> bool {
    app.current_scene().is_chat_pane()
}

pub(crate) fn scroll_tick(app: &mut App, down: bool) {
    if let Some((scroll, follow)) = app.modal_scroll_field() {
        if let Some(f) = follow {
            *f = false;
        }
        *scroll = if down {
            scroll.saturating_add(1)
        } else {
            scroll.saturating_sub(1)
        };
    } else if !transcript_plane_present(app) {
        // No transcript on screen; nothing to tick.
    } else if down {
        app.threads.pin_summary_line = None;
        app.threads.scroll = app
            .threads
            .scroll
            .saturating_add(4)
            .min(app.threads.max_scroll);
        if app.threads.scroll >= app.threads.max_scroll {
            app.threads.follow_bottom = true;
        }
    } else {
        // While a permission sheet is open the transcript stays scrollable,
        // so the wheel / page keys drive the thread behind it, not the
        // sheet's own body.
        app.threads.follow_bottom = false;
        app.threads.pin_summary_line = None;
        app.threads.scroll = app.threads.scroll.saturating_sub(4);
    }
}

pub(crate) fn scroll_transcript_page(app: &mut App, down: bool) {
    if !transcript_plane_present(app) {
        return;
    }
    let step = app.viewport.view_height.saturating_sub(1).max(1) as usize;
    app.threads.pin_summary_line = None;
    if down {
        app.threads.scroll = app
            .threads
            .scroll
            .saturating_add(step)
            .min(app.threads.max_scroll);
        if app.threads.scroll >= app.threads.max_scroll {
            app.threads.follow_bottom = true;
        }
    } else {
        app.threads.follow_bottom = false;
        app.threads.scroll = app.threads.scroll.saturating_sub(step);
    }
}

pub(crate) fn scroll_transcript_to_edge(app: &mut App, bottom: bool) {
    if !transcript_plane_present(app) {
        return;
    }
    app.threads.pin_summary_line = None;
    if bottom {
        app.threads.scroll = app.threads.max_scroll;
        app.threads.follow_bottom = true;
    } else {
        app.threads.scroll = 0;
        app.threads.follow_bottom = false;
    }
}

pub(crate) fn handle_wheel(
    app: &mut App,
    up: bool,
    x: u16,
    y: u16,
    runtime: &UiRuntime,
    viewed_session_id: &str,
) {
    use crate::shell::ui::UiKey;
    match app.viewport.ui.scene().hit_test(x, y).copied() {
        Some(
            UiKey::TabBar
            | UiKey::TabBarItem(_)
            | UiKey::TabBarPrev
            | UiKey::TabBarNext
            | UiKey::TabBarOverview,
        ) => {
            let total = app.surfaces.surfaces.tabs().len().max(1);
            let target_idx = if up {
                if app.surfaces.surfaces.active_tab_index() == 0 {
                    total - 1
                } else {
                    app.surfaces.surfaces.active_tab_index() - 1
                }
            } else {
                (app.surfaces.surfaces.active_tab_index() + 1) % total
            };
            activate_tab_at_index(app, target_idx, runtime, viewed_session_id);
        }
        Some(UiKey::Overlay(overlay)) => {
            if app.viewport.ui.contains(UiKey::Overlay(overlay), x, y) {
                if let Some(mut ent) = app.surfaces.surfaces.take_active_view() {
                    let action = if up {
                        input::InputAction::ScrollUp
                    } else {
                        input::InputAction::ScrollDown
                    };
                    let outcome = ent.handle_input(&action, app, viewed_session_id);
                    app.surfaces.surfaces.put_active_view(ent);
                    if outcome.is_consumed() {
                        return;
                    }
                }
                scroll_tick(app, !up);
            } else if app.active_dialog() == Some(crate::shell::surfaces::DialogKind::HistorySearch)
                && app.viewport.ui.contains(UiKey::Composer, x, y)
            {
                // The overlay barrier answers the pointer everywhere beneath
                // it; inside the history preview (the composer slot) the wheel
                // belongs to the preview, not to the draft editor the slot is
                // temporarily standing in for.
                let lines = if up { -3 } else { 3 };
                app.surfaces
                    .surfaces
                    .dlg_mut::<crate::shell::surfaces::HistorySearchDialog>()
                    .preview
                    .scroll_lines(lines);
            }
        }
        Some(UiKey::SettingsCategory(_)) => {
            app.surfaces.config_scroll = if up {
                app.surfaces.config_scroll.saturating_sub(1)
            } else {
                app.surfaces.config_scroll.saturating_add(1)
            };
        }
        Some(
            UiKey::OauthUrl | UiKey::OauthCode | UiKey::SettingsOption(_) | UiKey::SettingsRow(_),
        ) => scroll_tick(app, !up),
        Some(UiKey::ProviderDelete | UiKey::TrustReview) => {}
        Some(
            UiKey::Sheet(crate::shell::sheet::SheetKind::Permission) | UiKey::PermissionAction(_),
        ) if app.human.permission_show_details => {
            app.human.permission_scroll = if up {
                app.human.permission_scroll.saturating_sub(1)
            } else {
                app.human
                    .permission_scroll
                    .saturating_add(1)
                    .min(app.human.permission_max_scroll)
            };
        }
        Some(UiKey::Sheet(crate::shell::sheet::SheetKind::Question) | UiKey::QuestionOption(_)) => {
            app.human.question_modal_follow = false;
            app.human.question_scroll = if up {
                app.human.question_scroll.saturating_sub(1)
            } else {
                app.human.question_scroll.saturating_add(1)
            };
        }
        Some(UiKey::Completion | UiKey::CompletionItem(_)) => {
            let count = app.completions().len();
            if count > 0 {
                app.composer.suggestion_index = Some(if up {
                    match app.composer.suggestion_index {
                        Some(0) | None => count.saturating_sub(1),
                        Some(i) => i.saturating_sub(1),
                    }
                } else {
                    match app.composer.suggestion_index {
                        Some(i) if i + 1 < count => i + 1,
                        _ => 0,
                    }
                });
            }
        }
        Some(UiKey::Composer)
            if app.active_dialog() == Some(crate::shell::surfaces::DialogKind::HistorySearch) =>
        {
            // The composer slot is the history search's read-only preview
            // while Ctrl+R is open: the wheel over it scrolls the preview,
            // not the stashed draft editor that is not painted this frame.
            let lines = if up { -3 } else { 3 };
            app.surfaces
                .surfaces
                .dlg_mut::<crate::shell::surfaces::HistorySearchDialog>()
                .preview
                .scroll_lines(lines);
        }
        Some(UiKey::Composer) if app.step_input_scroll(up, 4).is_none() => {
            scroll_tick(app, !up);
        }
        Some(
            UiKey::Transcript
            | UiKey::Sticky
            | UiKey::Queue
            | UiKey::Activity
            | UiKey::ModelBar
            | UiKey::Context
            | UiKey::Performance
            | UiKey::Connection
            | UiKey::NoticesBadge,
        ) => {
            scroll_tick(app, !up);
        }
        _ => {}
    }
}

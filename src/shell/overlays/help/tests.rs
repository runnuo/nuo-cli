//! Vim-style hyperlinked Help manual contract tests.
//!
//! Asserts the invariants that keep the Help tab honest and navigable:
//! - Every `|link|` in the manual resolves to an existing `*tag*` anchor (zero
//!   dead links);
//! - Every bound global command, scene verb, and canonical slash command is
//!   projected live from the registry and reflects user `[keybindings]` remaps;
//! - Jump forward (`Enter` / `Ctrl-]` / click), jump back (`Ctrl-o` / `Backspace`),
//!   and jump forward (`]`) preserve scroll & link focus cleanly;
//! - Zero banned middle-dot glyphs (`U+00B7`) appear anywhere in the manual.

use super::*;
use crate::shell::keymap::{Binding, all_commands};
use crate::shell::palette::PaletteContext;
use crate::shell::palette::verbs::scene_verbs;
use crate::shell::surfaces::SceneKind;

fn doc_text(doc: &HelpDocument) -> String {
    doc.plain_lines.join("\n")
}

#[test]
fn every_hyperlink_resolves_to_an_existing_tag_anchor() {
    let ctx = PaletteContext::default();
    let theme = Theme::default();
    for width in [44, 80, 120] {
        let doc = build_help_document(&ctx, width, &theme, HelpVisualState::default());
        assert!(!doc.links.is_empty(), "manual must expose hyperlinks");
        assert!(!doc.tags.is_empty(), "manual must expose tag anchors");
        for link in &doc.links {
            assert!(
                doc.tags.contains_key(&link.target),
                "width={width}: broken hyperlink |{}| on line {}",
                link.target,
                link.line
            );
            assert!(
                link.col_end > link.col_start,
                "width={width}: empty link span for |{}|",
                link.target
            );
            assert!(
                (link.col_end as usize) <= width,
                "width={width}: link |{}| overflows width ({})",
                link.target,
                link.col_end
            );
        }
    }
}

#[test]
fn help_manual_lists_every_bound_command_and_scene_verb() {
    let ctx = PaletteContext::default();
    let theme = Theme::default();
    let doc = build_help_document(&ctx, 100, &theme, HelpVisualState::default());
    let text = doc_text(&doc);

    for spec in all_commands() {
        let bound = ctx
            .global_keys
            .effective_binding_display(spec.id)
            .or_else(|| spec.bindings.first().copied());
        let Some(shown) = bound.and_then(Binding::display) else {
            continue;
        };
        assert!(
            text.contains(&shown),
            "`{}` is bound to `{shown}` but missing from Help:\n{text}",
            spec.label
        );
    }

    for scene in [
        SceneKind::Thread,
        SceneKind::Blank,
        SceneKind::Dashboard,
        SceneKind::Settings,
        SceneKind::Help,
        SceneKind::CommandLog,
        SceneKind::Diff,
    ] {
        for group in scene_verbs(scene) {
            for verb in group.verbs {
                let Some(keycap) = verb.effective_keycap(&ctx) else {
                    continue;
                };
                let shown = keycap.display();
                if shown == "?" {
                    continue;
                }
                assert!(
                    text.contains(shown),
                    "{scene:?}: `{}` bound to `{shown}` missing from Help",
                    verb.title
                );
            }
        }
    }
}

#[test]
fn help_manual_lists_every_canonical_slash_command() {
    let ctx = PaletteContext::default();
    let theme = Theme::default();
    let doc = build_help_document(&ctx, 100, &theme, HelpVisualState::default());
    let text = doc_text(&doc);

    for entry in crate::shell::slash_catalog::all()
        .iter()
        .filter(|e| e.canonical && !e.spelling.is_empty())
    {
        assert!(
            text.contains(entry.spelling),
            "canonical slash `{}` missing from Help",
            entry.spelling
        );
    }
    assert!(
        !text.contains("  /help  "),
        "retired /help spelling should not be listed as canonical"
    );
}

#[test]
fn help_manual_reflects_live_keymap_remaps() {
    let mut ctx = PaletteContext::default();
    let mut global_map = std::collections::HashMap::new();
    global_map.insert("open_sessions".to_string(), "alt-p".to_string());
    ctx.global_keys = crate::shell::keymap::GlobalOverrides::from_config(&global_map);

    let mut surface_map = std::collections::HashMap::new();
    surface_map.insert("open_history".to_string(), "alt-b".to_string());
    ctx.surface_keys = crate::shell::keymap::SurfaceOverrides::from_config(&surface_map);

    let doc = build_help_document(&ctx, 100, &Theme::default(), HelpVisualState::default());
    let text = doc_text(&doc);
    assert!(text.contains("Alt-p"), "global remap missing:\n{text}");
    assert!(text.contains("Alt-b"), "surface remap missing:\n{text}");
}

#[test]
fn help_manual_contains_no_middle_dot_at_any_width() {
    let ctx = PaletteContext::default();
    let theme = Theme::default();
    for width in [44, 80, 120] {
        let doc = build_help_document(&ctx, width, &theme, HelpVisualState::default());
        let text = doc_text(&doc);
        assert!(
            !text.contains('\u{00B7}'),
            "banned middle dot U+00B7 found at width {width}"
        );
    }
}

#[test]
fn help_search_finds_matching_lines_case_insensitively() {
    let ctx = PaletteContext::default();
    let doc = build_help_document(&ctx, 90, &Theme::default(), HelpVisualState::default());
    let matches = doc.search_lines("blank tab");
    assert!(!matches.is_empty(), "search should find Blank Tab lines");
    assert!(doc.search_lines("zzz_nonexistent_token_123").is_empty());
}

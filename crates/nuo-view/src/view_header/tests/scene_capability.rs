//! Scene-name grammar and the scene capabilities the shell routes on.
//!
//! Two properties are declared here and nowhere else:
//!
//! - **Every scene has a name**, in three registers (human label, scene head,
//!   breadcrumb), and none of them is empty or stray-bracketed.
//! - **Exactly the chat scenes are the chat pane** (`[INV-SCENE-01]`). The whole
//!   shell derives from that one fact: which body the transcript pass draws,
//!   whether a composer keeps height, whether the hint bar exists, and whether
//!   ↑/↓ page a scene body or walk a chat list.
//!
//! Both are stated as totals over [`SceneKind::ALL`] rather than as literals at
//! each call site, because the literal set `Dashboard | Settings | CommandLog |
//! Diff` used to appear seven times — and a scene added to the enum would have
//! inherited a composer measured behind it with nothing to fail.

use super::{ClientTab, SceneKind};

/// The banned separator glyph (docs/reference/tui/visual-language.md §3), spelled
/// by code point so this assertion does not itself ship the character the
/// governance gate forbids in Rust source.
const MIDDLE_DOT: char = '\u{00B7}';

#[test]
fn every_scene_has_a_name_in_all_three_registers() {
    for scene in SceneKind::ALL {
        for (register, name) in [
            ("label", scene.label()),
            ("scene_label", scene.scene_label()),
            ("breadcrumb_label", scene.breadcrumb_label()),
        ] {
            assert!(!name.trim().is_empty(), "{scene:?} has an empty {register}");
            assert!(
                !name.contains(['[', ']']) && !name.contains(MIDDLE_DOT),
                "{scene:?} {register} carries badge/count syntax: {name:?}"
            );
            assert!(
                name == name.trim(),
                "{scene:?} {register} has surrounding whitespace: {name:?}"
            );
        }
    }
}

#[test]
fn scene_names_are_distinct_so_a_header_cannot_name_the_wrong_scene() {
    let mut labels: Vec<&str> = SceneKind::ALL.iter().map(|s| s.label()).collect();
    let total = labels.len();
    labels.sort_unstable();
    labels.dedup();
    assert_eq!(total, labels.len(), "two scenes share a label");
}

#[test]
fn only_the_chat_scenes_are_the_chat_pane() {
    // The one capability the shell routes on. Stated as a total claim: a new
    // scene must decide whether it is a chat pane, and the answer defaults to
    // nothing.
    for scene in SceneKind::ALL {
        assert_eq!(
            scene.is_chat_pane(),
            matches!(scene, SceneKind::Thread | SceneKind::Subagent),
            "{scene:?}'s chat-pane answer must be deliberate"
        );
    }
    assert!(
        SceneKind::Thread.is_chat_pane(),
        "the live thread is the chat pane by definition"
    );
}

#[test]
fn only_thread_readings_stand_on_a_thread() {
    // `[INV-HOME-01]`: "does this scene have a thread subject?" is a
    // declared capability, asked by `ask_thread`, by the unseen-outcome
    // bookkeeping, and by the tab-container discipline. Stated as a total so a
    // new scene cannot inherit "no subject" (or a subject) by omission.
    for scene in SceneKind::ALL {
        let on_thread = matches!(
            scene,
            SceneKind::Thread | SceneKind::Subagent | SceneKind::CommandLog | SceneKind::Diff
        );
        assert_eq!(
            scene.has_thread_subject(),
            on_thread,
            "{scene:?}'s thread-subject answer must be deliberate"
        );
        assert_eq!(
            scene.belongs_to_thread(),
            on_thread,
            "{scene:?}'s tab-container answer must match its subject"
        );
        // Every scene that stands on a thread is a chat pane or a reading of
        // one; the conversation is where the thread's subject is visible.
        assert!(
            !scene.has_thread_subject() || scene.is_chat_pane() || on_thread,
            "a subject-bearing scene must be reachable from a thread tab"
        );
    }
}

#[test]
fn the_empty_desk_stands_on_no_tab() {
    // `Home` is the client's empty desk, not a workspace. It is not a
    // chat pane, it belongs to no tab, and — the part that matters — no tab
    // container may host it, so a `Home` pill can never exist.
    assert!(!SceneKind::Home.is_chat_pane());
    assert!(!SceneKind::Home.belongs_to_thread());
    assert!(!SceneKind::Home.has_thread_subject());
    assert_eq!(
        SceneKind::default(),
        SceneKind::Home,
        "a router that owns no tab owns no workspace"
    );
}

#[test]
fn every_tab_container_rejects_the_empty_desk() {
    // The container discipline is the enforcement point for
    // `[INV-HOME-01]`: `accepts_scene` is what `push_scene` consults, and every
    // `TabKind` must refuse `Home`.
    for tab in [
        ClientTab::thread("t", Some("T")),
        ClientTab::dashboard(),
        ClientTab::settings(),
        ClientTab::help(),
    ] {
        assert!(
            !tab.accepts_scene(SceneKind::Home),
            "{:?} must never host the empty desk",
            tab.kind
        );
    }
}

#[test]
fn scene_labels_are_distinct_so_the_scene_bar_cannot_name_two_scenes_alike() {
    // `scene_label` is the SceneBar's identity register. A duplicate would let two
    // scenes paint the same head, and the user would have no way to tell which one
    // they are standing in.
    let mut heads: Vec<&str> = SceneKind::ALL
        .iter()
        .map(|scene| scene.scene_label())
        .collect();
    let total = heads.len();
    heads.sort_unstable();
    heads.dedup();
    assert_eq!(total, heads.len(), "two scenes share a scene_label");
}

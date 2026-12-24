use super::*;
use crate::Theme;
use crate::tools::shell_output::OutputCoverage;
use nuo_protocol::{ShellTermination, ToolOutput};
use nuo_ui_view::{UiNode, UiView};
use unicode_width::UnicodeWidthStr;

#[test]
fn termination_footer_renders_stream_guard_warning() {
    let theme = crate::Theme::default();
    let footer = termination_footer(
        ShellTermination::StreamGuard,
        &theme,
        theme.match_title_surface(),
    );
    assert!(footer.is_some());
    let (text, style) = footer.unwrap();
    assert_eq!(text, "terminated — output limit reached");
    assert_eq!(style.fg, theme.warn());
    assert_eq!(style.bg, theme.match_title_surface());
}

#[test]
fn termination_footer_renders_professional_supervisor_verdicts() {
    let theme = crate::Theme::default();
    let surface = theme.match_title_surface();

    let timeout = termination_footer(ShellTermination::Timeout, &theme, surface).unwrap();
    assert_eq!(timeout.0, "terminated — timed out");
    assert_eq!(timeout.1.fg, theme.warn());

    let cancelled = termination_footer(ShellTermination::Cancelled, &theme, surface).unwrap();
    assert_eq!(cancelled.0, "terminated — cancelled");
    assert_eq!(cancelled.1.fg, theme.err());

    let idle = termination_footer(ShellTermination::IdleBlocked, &theme, surface).unwrap();
    assert_eq!(idle.0, "terminated — idle timeout");

    let input = termination_footer(ShellTermination::InputUnanswered, &theme, surface).unwrap();
    assert_eq!(input.0, "terminated — input prompt unanswered");

    let interactive =
        termination_footer(ShellTermination::InteractiveBlocked, &theme, surface).unwrap();
    assert_eq!(interactive.0, "not started — command asks for input");

    let detached = termination_footer(ShellTermination::Detached, &theme, surface).unwrap();
    assert_eq!(detached.0, "moved to background — still running");

    assert!(termination_footer(ShellTermination::Exited, &theme, surface).is_none());
}

/// the footer must name *which* copy is short. A step whose
/// structured payload crossed the model watermark still holds every row on
/// screen, so it may not claim the screen kept a partial log.
#[test]
fn coverage_footer_names_the_short_copy() {
    assert_eq!(coverage_footer(OutputCoverage::Full), None);
    assert_eq!(
        coverage_footer(OutputCoverage::ModelTruncated),
        Some("output truncated for model context"),
        "the screen holds the whole log; only the model's copy was cut",
    );
    assert_eq!(
        coverage_footer(OutputCoverage::CutBeforeUi),
        Some("output truncated, partial kept"),
        "a payload cut before the UI keeps the older, graver wording",
    );
}

/// The fold label must disclose a hidden failure site the user cannot see
/// (`[INV-FOLD-01]`): drawing only a count leaves the diagnosis unreachable.
#[test]
fn fold_label_surfaces_the_first_hidden_failure_signature() {
    let hidden = vec![
        "compiling foo".to_string(),
        "error[E0425]: cannot find value `config` in this scope".to_string(),
        "panicked at src/main.rs:9".to_string(),
    ];
    assert_eq!(
        first_salient_signature(&hidden).as_deref(),
        Some("error[E0425]: cannot find value `config` in this scope"),
    );
    assert_eq!(first_salient_signature(&["quiet line".to_string()]), None);
}

/// A signature may only be shown in full, at a word boundary, or not at all.
///
/// `[INV-FOLD-01]` wants the hidden failure site named; correctness wants the
/// name to stay *the same name*. A column-boundary cut turned
/// `error[E0425]: …` into `error[E042…` — an identifier for an error that
/// does not exist — at exactly the widths where a reader most needs the code.
#[test]
fn fold_signature_truncates_at_word_boundaries_or_not_at_all() {
    let signature = "error[E0425]: cannot find value `config` in this scope";

    // Wide enough: verbatim, unchanged.
    assert_eq!(
        fold_signature_for_budget(signature, 200, "…").as_deref(),
        Some(signature)
    );
    // Exactly its own width: still verbatim (no gratuitous ellipsis).
    assert_eq!(
        fold_signature_for_budget(signature, signature.width(), "…").as_deref(),
        Some(signature)
    );

    // Every intermediate budget: the leading token always survives whole, and
    // the fragment always ends on a word plus the marker.
    for budget in 14..signature.len() {
        let Some(shown) = fold_signature_for_budget(signature, budget, "…") else {
            continue;
        };
        assert!(
            shown.width() <= budget,
            "`{shown}` overflows its {budget}-column budget"
        );
        assert!(
            shown.starts_with("error[E0425]"),
            "the error code is the part a reader greps for, budget {budget} gave `{shown}`"
        );
        assert!(
            shown.ends_with('…'),
            "a truncated signature says so, budget {budget} gave `{shown}`"
        );
        // The text before the marker is whole-token prefix of the source.
        let body = shown.trim_end_matches('…');
        assert!(
            signature.starts_with(body),
            "`{body}` must be a prefix of the signature"
        );
        let boundary = &signature[body.len()..];
        assert!(
            boundary.is_empty() || boundary.starts_with(' '),
            "`{body}` must end on a token boundary, not mid-token"
        );
    }

    // Below the floor: nothing, rather than a token that does not exist.
    assert_eq!(fold_signature_for_budget(signature, 4, "…"), None);
    // A single unbreakable token cannot be truncated honestly either.
    assert_eq!(fold_signature_for_budget("error[E0425]", 8, "…"), None);
    // A path is one token, so it is dropped whole rather than cut: naming
    // `src/` would assert a location that does not exist.
    assert_eq!(
        fold_signature_for_budget("panicked at src/main.rs:9", 20, "…").as_deref(),
        Some("panicked at…")
    );
    assert_eq!(
        fold_signature_for_budget("panicked at src/main.rs:9", 30, "…").as_deref(),
        Some("panicked at src/main.rs:9")
    );
}

fn render(result: &ToolOutput) -> String {
    ui_view::tests::render_result(result, 100, 40, &Theme::default())
        .0
        .join("\n")
}

#[test]
fn ascii_footer_and_fold_marker_respect_the_terminal_budget() {
    let theme = Theme {
        glyphs: graticule_canvas::ASCII_GLYPHS,
        ..Default::default()
    };
    let (message, _) =
        termination_footer(ShellTermination::Timeout, &theme, theme.code_surface()).unwrap();
    assert_eq!(message, "terminated - timed out");
    let signature = "error[E0425]: cannot find value";
    let cut = fold_signature_for_budget(signature, 23, theme.glyphs.ellipsis).unwrap();
    assert_eq!(cut, "error[E0425]: cannot...");
    assert!(cut.width() <= 23);
}

#[test]
fn diff_line_numbers_are_from_the_payload_and_never_from_local_files() {
    let dir = tempfile::tempdir().unwrap();
    let file_path = dir.path().join("a.rs");
    std::fs::write(&file_path, "other\n".repeat(41) + "old\n").unwrap();
    for (start_line, expected) in [(0, 1), (17, 17), (usize::MAX, 1)] {
        let result = ToolOutput::Patch {
            path: file_path.to_string_lossy().into_owned(),
            op: nuo_protocol::PatchOp::Edit,
            old: "old\n".into(),
            new: "new\n".into(),
            start_line,
            warnings: vec![],
        };
        let lines = render(&result);
        assert!(
            lines.contains(&format!("@@ -{expected} +{expected} @@")),
            "{lines}"
        );
    }
}

#[test]
fn typed_and_restored_results_use_identical_renderers() {
    for result in [
        ToolOutput::Listing {
            entries: vec!["src/main.rs".into(), "src/lib.rs".into()],
            total: Some(2),
            truncated: false,
            hint: None,
        },
        ToolOutput::Matches {
            pattern: "hello".into(),
            lines: vec![
                "src/main.rs:21:hello".into(),
                "src/main.rs:22:hello again".into(),
            ],
        },
        ToolOutput::Code {
            lang: Some("rs".into()),
            text: "42: preserved\n43: preserved too".into(),
            start_line: 76,
            prefix: None,
            suffix: None,
            version: None,
        },
        ToolOutput::Error {
            message: "failure".into(),
            detail: Some("reason".into()),
        },
        ToolOutput::Image {
            mime: "image/png".into(),
            data: "YWJj".into(),
        },
    ] {
        let restored = ToolOutput::View {
            view: result.to_ui_view().unwrap(),
            text: "not the display".into(),
            failed: result.is_error(),
        };
        let actual = render(&result);
        assert_eq!(actual, render(&restored));
        assert!(!actual.contains("not the display"));
        match result {
            ToolOutput::Listing { .. } => {
                assert_eq!(actual.matches("src/").count(), 1);
                assert!(actual.contains("main.rs") && actual.contains("lib.rs"));
            }
            ToolOutput::Matches { .. } => {
                assert_eq!(actual.matches("src/main.rs").count(), 1);
                assert!(actual.contains("21:hello") && actual.contains("22:hello again"));
            }
            ToolOutput::Code { .. } => {
                assert!(actual.contains("42: preserved"));
                assert!(actual.contains("76") && actual.contains("77"));
            }
            ToolOutput::Error { .. } => {
                assert!(actual.contains("failure") && actual.contains("reason"))
            }
            ToolOutput::Image { .. } => assert!(actual.contains("image/png")),
            _ => unreachable!(),
        }
    }
}

#[test]
fn text_fallback_never_reparses_or_strips_apparent_tool_framing() {
    let text =
        "[Lines 100-102 of 500 from `src/lib.rs`]\n100 | fn first() {}\n101 | fn second() {}";
    let actual = render(&ToolOutput::Text(text.into()));
    for line in text.lines() {
        assert!(actual.contains(line), "{actual}");
    }
}

#[test]
fn fallback_displays_once_for_unknown_nodes_or_future_versions() {
    let mut view = UiView::new(
        UiNode::column("root", vec![UiNode::Unknown, UiNode::Unknown]),
        "fallback",
    );
    for future in [false, true] {
        if future {
            view.version += 1;
            view.root = UiNode::text("future", "unrecognized semantics");
        }
        let result = ToolOutput::View {
            text: "model-only".into(),
            view: view.clone(),
            failed: false,
        };
        let actual = render(&result);
        assert_eq!(actual.matches("fallback").count(), 1);
        assert!(!actual.contains("unrecognized semantics") && !actual.contains("model-only"));
    }
}

#[test]
fn selecting_a_composite_view_copies_the_visible_text_not_the_model_observation() {
    use crate::model::document::TranscriptMessage;
    use crate::model::layout::SemanticCursor;
    use crate::model::selection::{SelectionState, get_selected_text};
    use nuo_ui_view::{ShellStream, UiListItem, UiTerminalLine};

    let result = ToolOutput::view(
        "model-only text",
        UiView::new(
            UiNode::column(
                "root",
                vec![
                    UiNode::text("intro", "café"),
                    UiNode::code("source", Some("rust".to_string()), "let x = 42;", Some(100)),
                    UiNode::Terminal {
                        id: "nested".into(),
                        command: "echo foo".into(),
                        lines: vec![UiTerminalLine {
                            stream: ShellStream::Out,
                            text: "foo".into(),
                        }],
                        exit: Some(1),
                        termination: Default::default(),
                        truncated: false,
                        note: None,
                    },
                    UiNode::list("items", vec![UiListItem::new("βeta")]),
                ],
            ),
            "text fallback",
        ),
    );
    let mut message = TranscriptMessage::tool_step("a", "custom", "{}");
    message.finish_tool_step("a", result.to_text(), result.clone(), 10);
    message.pin_tool_step_expanded(true);
    let (_, layout) = ui_view::tests::render_result(&result, 80, 20, &Theme::default());
    let rendered = layout.rendered_block(0, 1).unwrap();
    let mut checked = 0;
    for region in layout.regions().iter().filter(|r| r.is_text_region()) {
        assert_eq!(region.block_idx, 1);
        assert_eq!(&rendered[region.start_byte..region.end_byte], region.text);
        let copied = get_selected_text(
            &SelectionState::Range {
                anchor: SemanticCursor::new(0, 1, region.start_byte),
                head: SemanticCursor::new(0, 1, region.end_byte - 1),
            },
            std::slice::from_ref(&message),
            &|mi, bi| layout.rendered_block(mi, bi),
            None,
        );
        assert_eq!(copied.as_deref(), Some(region.text.as_str()));
        checked += 1;
    }
    assert!(checked >= 6, "only {checked} selectable rows");
}

#[test]
fn image_restore_shows_metadata_without_base64() {
    let result = ToolOutput::Image {
        mime: "image/png".into(),
        data: "aGlkZGVu".into(),
    };
    let mut view = result.to_ui_view().unwrap();
    assert!(!render(&result).contains("aGlkZGVu"));
    view.strip_image_data();
    let restored = ToolOutput::view("image", view);
    assert_eq!(render(&result), render(&restored));
    assert!(render(&restored).contains("6 B"));
}

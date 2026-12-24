//! Snapshot baselines and interaction tests for tool-step rendering.

use super::helpers::{
    render_grid, render_grid_with_map, tool_step, tool_step_streaming, tool_step_structured,
};
use nuo_view::model::layout::COMMAND_INVOCATION_BLOCK_IDX;
use nuo_view::model::selection::SelectionState;

#[test]
fn read_expanded_renders_code_block() {
    let m = tool_step_structured(
        "read",
        r#"{"path":"src/lib.rs"}"#,
        nuo_protocol::ToolOutput::Code {
            lang: Some("rs".into()),
            text: "fn main() {\n    let x = 1;\n}\n".into(),
            start_line: 1,
            prefix: None,
            suffix: None,
            version: None,
        },
        true,
    );
    insta::assert_snapshot!(render_grid(&m, 80, 40));
}

#[test]
fn read_with_offset_numbers_from_start_line() {
    // A structured `Code` carrying `start_line: 100` (as `read` emits
    // when called with `offset: 100`) must number the gutter 100, 101, … —
    // not restart at 1. Also locks that the gutter column widens to fit
    // three-digit line numbers instead of overflowing.
    let m = tool_step_structured(
        "read",
        r#"{"path":"src/lib.rs","offset":100}"#,
        nuo_protocol::ToolOutput::Code {
            lang: Some("rs".into()),
            text: "fn a() {}\nfn b() {}\nfn c() {}\n".into(),
            start_line: 100,
            prefix: None,
            suffix: None,

            version: None,
        },
        true,
    );
    insta::assert_snapshot!(render_grid(&m, 80, 40));
}

#[test]
fn read_structured_code_hides_model_framing_and_numbers_from_offset() {
    // The structured `Code` carries model-facing `prefix`/`suffix` framing; the
    // renderer must draw only the pure `text` with a gutter based at
    // `start_line` — never the `[Lines …]` header or the continuation hint.
    let m = tool_step_structured(
        "read",
        r#"{"path":"src/lib.rs","offset":100,"limit":2}"#,
        nuo_protocol::ToolOutput::Code {
            lang: Some("rs".into()),
            text: "fn a() {}\nfn b() {}".into(),
            start_line: 100,
            prefix: Some("[Lines 100-101 of 500 from `src/lib.rs`]".into()),
            suffix: Some("[398 more lines — read with offset=102]".into()),

            version: None,
        },
        true,
    );
    let grid = render_grid(&m, 80, 40);
    assert!(grid.contains("100 fn a() {}"), "grid:\n{grid}");
    assert!(grid.contains("101 fn b() {}"), "grid:\n{grid}");
    assert!(!grid.contains("[Lines"), "model framing leaked:\n{grid}");
    assert!(
        !grid.contains("more lines"),
        "continuation hint leaked:\n{grid}"
    );
}

#[test]
fn raw_text_keeps_apparent_framing_and_line_numbers_for_any_tool() {
    let raw = "[Lines 100-102 of 500 from `src/lib.rs`]\n 100 | fn a() {}\n 101 | fn b() {}\n 102 | fn c() {}\n[398 more lines — read with offset=103]";
    for name in ["read", "other:extension"] {
        let m = tool_step(
            name,
            r#"{"path":"src/lib.rs","offset":100,"limit":3}"#,
            Some(raw),
            true,
        );
        let grid = render_grid(&m, 80, 40);
        for line in raw.lines() {
            assert!(grid.contains(line), "missing {line:?} in {grid}");
        }
    }
}

#[test]
fn execute_command_expanded_renders_structured_shell() {
    // Structured Shell: stdout and stderr render as separate color bands and a
    // non-zero exit produces an `exit N` footer (the failure is also reflected
    // in the header status glyph). This is the command path in production
    // post-; the marker-sniffing test above covers the legacy fallback.
    let m = tool_step_structured(
        "execute_command",
        r#"{"command":"cargo test"}"#,
        nuo_protocol::ToolOutput::Shell {
            command: "cargo test".into(),
            stdout: "running 3 tests\n...\ntest result: ok. 3 passed".into(),
            stderr: "warning: unused import".into(),
            lines: Vec::new(),
            exit: Some(1),
            truncated: false,
            truncated_note: None,
            termination: nuo_protocol::ShellTermination::Exited,
            detached_job_id: None,
        },
        true,
    );
    insta::assert_snapshot!(render_grid(&m, 80, 40));
}

#[test]
fn execute_command_expanded_preserves_stdout_stderr_interleaving() {
    // Regression for the "all-stdout-then-all-stderr" reorder symptom: when
    // `lines` is populated, the renderer must emit them in arrival order, not
    // bucketed by stream. Here a stderr line sits *between* two stdout lines,
    // so a correct render shows `warning: b` between `Compiling a` and
    // `Compiling c` — not pinned to the bottom.
    use nuo_protocol::{ShellLine, ShellStream};
    let m = tool_step_structured(
        "execute_command",
        r#"{"command":"cargo build"}"#,
        nuo_protocol::ToolOutput::Shell {
            command: "cargo build".into(),
            stdout: "Compiling a\nCompiling c".into(),
            stderr: "warning: b".into(),
            lines: vec![
                ShellLine {
                    stream: ShellStream::Out,
                    text: "Compiling a".into(),
                },
                ShellLine {
                    stream: ShellStream::Err,
                    text: "warning: b".into(),
                },
                ShellLine {
                    stream: ShellStream::Out,
                    text: "Compiling c".into(),
                },
            ],
            exit: Some(0),
            truncated: false,
            truncated_note: None,
            termination: nuo_protocol::ShellTermination::Exited,
            detached_job_id: None,
        },
        true,
    );
    insta::assert_snapshot!(render_grid(&m, 80, 40));
}

#[test]
fn execute_command_expanded_folds_long_output_keeping_tail_events() {
    // A long stdout (well past HEAD + TAIL + 1 = 7 lines) folds its middle
    // into a single `⋯ N lines hidden` row, while the head, the tail, and the
    // trailing `exit 1` event footer all stay visible. This is the fix for the
    // "verbose stdout buries the exit code" symptom on an expanded command step.
    let stdout = (1..=20)
        .map(|i| format!("line {i}"))
        .collect::<Vec<_>>()
        .join("\n");
    let m = tool_step_structured(
        "execute_command",
        r#"{"command":"cargo build"}"#,
        nuo_protocol::ToolOutput::Shell {
            command: "cargo build".into(),
            stdout,
            stderr: String::new(),
            lines: Vec::new(),
            exit: Some(1),
            truncated: false,
            truncated_note: None,
            termination: nuo_protocol::ShellTermination::Exited,
            detached_job_id: None,
        },
        true,
    );
    insta::assert_snapshot!(render_grid(&m, 80, 40));
}

/// The `$` line is the most obviously copyable row in the whole transcript, and
/// it used to be the one row that could not be selected: it was painted with
/// `ctx.paint`, so it registered no region at all.
///
/// A drag that starts on the rail, runs across the prompt and into the output
/// must yield the command and the output — one ordinary copy — with the rail and
/// the `$` left out of the payload, while the painted row still *shows* them.
#[test]
fn dragging_from_the_dollar_prompt_copies_the_command_and_its_output() {
    use nuo_view::model::layout::SemanticCursor;

    let m = tool_step_structured(
        "execute_command",
        r#"{"command":"cargo build"}"#,
        nuo_protocol::ToolOutput::Shell {
            command: "cargo build".into(),
            stdout: "Compiling a\nCompiling b".into(),
            stderr: String::new(),
            lines: Vec::new(),
            exit: Some(0),
            truncated: false,
            truncated_note: None,
            termination: nuo_protocol::ShellTermination::Exited,
            detached_job_id: None,
        },
        true,
    );
    let (grid, map) = render_grid_with_map(&m, 80, 20);

    // The painted block still states the invocation. It is flush-left: there is
    // no rail, so the `$` is the body's only per-row mark.
    assert!(
        grid.contains("$ cargo build"),
        "the prompt line must still be painted:\n{grid}"
    );
    assert!(
        !grid.contains('│'),
        "a command body carries no left track — it would be copied out with the \
         output by a shift-drag:\n{grid}"
    );

    // Locate the rows from the map rather than assuming the step's top: the
    // summary row and the body's top gap sit above them, and a hard-coded row
    // index would silently drift the day either gap changes.
    let prompt_row = map
        .regions()
        .iter()
        .find(|r| r.text.contains("cargo build"))
        .expect("the prompt row is addressable")
        .rect
        .y;
    let last_output_row = map
        .regions()
        .iter()
        .filter(|r| !r.text.is_empty())
        .map(|r| r.rect.y)
        .max()
        .expect("the body rows are addressable");

    // A drag from the very left margin of the invocation row — before the block,
    // on the `$` — down through the last output row.
    let anchor = map
        .cursor_at(0, prompt_row)
        .expect("the prompt row resolves a cursor");
    let head = map
        .cursor_at(40, last_output_row)
        .expect("the output row resolves a cursor");
    let sel = SelectionState::Range { anchor, head };
    let copied = crate::shell::event_loop::transcript::extract_selection_text(
        &sel,
        std::slice::from_ref(&m),
        "",
        &map,
        None,
    )
    .expect("a drag over the prompt and output must copy");

    assert_eq!(
        copied, "cargo build\nCompiling a\nCompiling b",
        "the `$` is display chrome, never clipboard content"
    );
    let _ = SemanticCursor::new(0, 0, 0);
}

/// A command step whose `command` is `command`, expanded, with no output.
fn command_step(command: &str) -> nuo_view::model::document::TranscriptMessage {
    tool_step_structured(
        "execute_command",
        "{}",
        nuo_protocol::ToolOutput::Shell {
            command: command.into(),
            stdout: String::new(),
            stderr: String::new(),
            lines: Vec::new(),
            exit: Some(0),
            truncated: false,
            truncated_note: None,
            termination: nuo_protocol::ShellTermination::Exited,
            detached_job_id: None,
        },
        true,
    )
}

/// Every invocation region must quote the model's own bytes at the offset it
/// registered.
///
/// This is in one assertion, and it is the property a reader never
/// sees break until they copy: a region whose `text` is not
/// `raw[start_byte..][..len]` still paints correctly, and only the drag-and-copy
/// path — which slices the block with those offsets — reveals the mismatch.
fn assert_invocation_regions_quote_the_model(
    m: &nuo_view::model::document::TranscriptMessage,
    map: &nuo_view::model::layout::LayoutMap,
) {
    let invocation: Vec<_> = map
        .regions()
        .iter()
        .filter(|r| r.block_idx == COMMAND_INVOCATION_BLOCK_IDX)
        .collect();
    assert!(!invocation.is_empty(), "the invocation must be addressable");
    for region in invocation {
        let end = region.start_byte + region.text.len();
        assert!(
            end <= m.raw.len(),
            "region {region:?} runs past the stored block ({} bytes)",
            m.raw.len()
        );
        assert_eq!(
            &m.raw[region.start_byte..end],
            region.text,
            "region {region:?} does not quote the model's bytes"
        );
    }
}

/// A command string that spans lines — a heredoc, or a script the caller wrote
/// with real newlines — is **one** invocation, so it earns **one** `$`.
///
/// A `$` per line reads as a receipt for commands that never ran: four separate
/// `python3` invocations instead of one script, each with its own exit status in
/// the reader's mind. Continuation lines therefore hold the prompt's columns open
/// (so the text edge is straight) without claiming an act — the same rule that
/// keeps a soft-wrapped row from repeating the prompt.
#[test]
fn a_multi_line_command_is_one_invocation_and_earns_one_prompt() {
    let command = "cd /data/projects/nuo && python3 - <<'PY'\np='docs/adr/0301-x.md'\nprint(open(p).read())\nPY";
    let m = command_step(command);
    let (grid, map) = render_grid_with_map(&m, 80, 40);
    assert_eq!(
        grid.matches("$ ").count(),
        1,
        "one invocation must paint exactly one prompt:\n{grid}"
    );

    // The continuation rows hold the prompt's width, so every line of the
    // command starts at the same column as the first line's text.
    let first = grid
        .lines()
        .find(|l| l.trim_start().starts_with("$ cd "))
        .expect("the invocation row is painted");
    let text_col = first.find("cd ").expect("the prompt precedes the command");
    for cont in ["p='docs", "print(open(p)", "PY"] {
        let row = grid
            .lines()
            .find(|l| l.trim_start().starts_with(cont))
            .unwrap_or_else(|| panic!("`{cont}` must be painted:\n{grid}"));
        assert_eq!(
            row.find(cont),
            Some(text_col),
            "`{cont}` must hold the prompt column instead of repeating the `$`:\n{grid}"
        );
    }
    assert_invocation_regions_quote_the_model(&m, &map);
}

/// The invocation block's rows index the **whole** command string, so a drag
/// that starts on the first line and ends on a later one copies the command as
/// it was written.
///
/// Registering every line at offset 0 — the bug this pins — makes the block's
/// regions overlap, and the copy path then drops or mis-slices every
/// continuation line: the reader gets a receipt for bytes the command does not
/// contain.
#[test]
fn a_multi_line_command_copies_from_the_byte_offsets_it_registers() {
    const COMMAND: &str = "echo one\necho two";
    let m = command_step(COMMAND);
    let (grid, map) = render_grid_with_map(&m, 80, 40);
    let invocation: Vec<_> = map
        .regions()
        .iter()
        .filter(|r| r.block_idx == COMMAND_INVOCATION_BLOCK_IDX)
        .collect();
    assert_eq!(invocation.len(), 2, "one region per command line:\n{grid}");
    assert_eq!(invocation[0].start_byte, 0);
    assert_eq!(invocation[1].text, "echo two");
    assert_eq!(
        invocation[1].start_byte,
        "echo one\n".len(),
        "a continuation row anchors at its true offset in the command string"
    );

    let anchor = map
        .cursor_at(0, invocation[0].rect.y)
        .expect("the first command row resolves a cursor");
    let head = map
        .cursor_at(40, invocation[1].rect.y)
        .expect("the second command row resolves a cursor");
    let copied = crate::shell::event_loop::transcript::extract_selection_text(
        &SelectionState::Range { anchor, head },
        std::slice::from_ref(&m),
        "",
        &map,
        None,
    )
    .expect("a drag across the invocation must copy");
    assert_eq!(
        copied, COMMAND,
        "the whole invocation is one copyable range"
    );
    assert_invocation_regions_quote_the_model(&m, &map);
}

/// A soft-wrapped invocation is still one invocation: the wrap repeats the
/// column, never the `$`, and the hit-test inside the held column resolves to
/// the **continuation row's** first byte.
///
/// The second half is what a `prefix_cols` of 0 would cost: every click on a
/// wrapped command line would resolve to byte 0 of the first line, so a drag
/// started there would select the wrong end of the command.
#[test]
fn a_wrapped_invocation_holds_its_columns_and_never_repeats_the_prompt() {
    let command = "cargo build --release --features alpha,beta,gamma,delta,epsilon";
    let m = command_step(command);
    let (grid, map) = render_grid_with_map(&m, 40, 40);
    assert_eq!(
        grid.matches("$ ").count(),
        1,
        "a wrapped invocation must not repeat the prompt:\n{grid}"
    );

    let invocation: Vec<_> = map
        .regions()
        .iter()
        .filter(|r| r.block_idx == COMMAND_INVOCATION_BLOCK_IDX)
        .collect();
    assert!(
        invocation.len() > 1,
        "the command must wrap to exercise the continuation rows:\n{grid}"
    );
    let second = invocation[1];
    assert_eq!(
        second.prefix_cols, invocation[0].prefix_cols,
        "the wrap must hold the same text edge as the row it continues"
    );
    assert!(second.prefix_cols > 0, "the wrap holds the prompt column");
    assert!(second.start_byte > 0, "the wrap continues the same line");
    assert_eq!(
        map.cursor_at(0, second.rect.y).map(|c| c.byte_offset),
        Some(second.start_byte),
        "a click inside the held column resolves to this row's first byte"
    );
    assert_invocation_regions_quote_the_model(&m, &map);
}

/// A command carrying a tab or a CRLF paste is resolved **at the derivation**,
/// so the block model stores exactly the rows the painter paints.
///
/// The two used to diverge: the painter re-flowed the row and advanced by the
/// re-flowed length while the model stored the raw command, so one `\t` shifted
/// every following row's selection. The assertion is deliberately about identity
/// — the painted rows, the stored block, and the copy are the same bytes — not
/// about where a tab stop lands, so it cannot be satisfied by hard-coding the
/// same arithmetic in two places.
#[test]
fn a_command_with_control_bytes_stores_the_rows_it_paints() {
    let command = "printf \"a\tb\r\nls -1";
    let m = command_step(command);
    let (grid, map) = render_grid_with_map(&m, 80, 40);
    assert!(
        !grid.contains('\t') && !grid.contains('\r'),
        "a control byte must never reach the grid:\n{grid:?}"
    );
    assert!(
        !m.raw.contains('\t') && !m.raw.contains('\r'),
        "the block model must hold the resolved rows, got {:?}",
        m.raw
    );
    // The paste's trailing `\r` is not a second, blank invocation line.
    assert_eq!(
        m.raw.lines().collect::<Vec<_>>(),
        vec![&m.raw.lines().next().expect("a first row"), "ls -1"],
        "the CRLF paste keeps one row per command line"
    );

    let invocation: Vec<_> = map
        .regions()
        .iter()
        .filter(|r| r.block_idx == COMMAND_INVOCATION_BLOCK_IDX)
        .collect();
    let anchor = map
        .cursor_at(0, invocation[0].rect.y)
        .expect("the first row resolves a cursor");
    let last = invocation.last().expect("the invocation is addressable");
    let head = map
        .cursor_at(last.rect.x + 30, last.rect.y)
        .expect("the last row resolves a cursor");
    let copied = crate::shell::event_loop::transcript::extract_selection_text(
        &SelectionState::Range { anchor, head },
        std::slice::from_ref(&m),
        "",
        &map,
        None,
    )
    .expect("a drag across the invocation must copy");
    assert_eq!(
        copied, m.raw,
        "the drag must copy the bytes the model stores — a re-flowed row would \
         shift the second line's offsets"
    );
    assert_invocation_regions_quote_the_model(&m, &map);
}

/// The fold block offers two verbs, so it needs two hit targets: a click on
/// `copy hidden` must not open the log, and a click on `view full log` must not
/// copy. Both live inside one sentence, so the targets are clause-wide rather
/// than key-wide — a user who clicks the words `view full log` means that verb.
#[test]
fn the_fold_block_registers_one_hit_target_per_verb() {
    use nuo_view::model::layout::{TOOL_FOLD_BLOCK_IDX, TOOL_FOLD_COPY_BLOCK_IDX};

    let stdout = (1..=20)
        .map(|i| format!("line {i}"))
        .collect::<Vec<_>>()
        .join("\n");
    let m = tool_step_structured(
        "execute_command",
        r#"{"command":"cargo build"}"#,
        nuo_protocol::ToolOutput::Shell {
            command: "cargo build".into(),
            stdout,
            stderr: String::new(),
            lines: Vec::new(),
            exit: Some(0),
            truncated: false,
            truncated_note: None,
            termination: nuo_protocol::ShellTermination::Exited,
            detached_job_id: None,
        },
        true,
    );
    let (grid, map) = render_grid_with_map(&m, 80, 20);

    let view = map
        .regions()
        .iter()
        .find(|r| r.block_idx == TOOL_FOLD_BLOCK_IDX)
        .expect("the view verb owns a region");
    let copy = map
        .regions()
        .iter()
        .find(|r| r.block_idx == TOOL_FOLD_COPY_BLOCK_IDX)
        .expect("the copy verb owns a region");

    // The two targets do not overlap: one click, one verb.
    assert!(
        view.rect.x + view.rect.width <= copy.rect.x
            || copy.rect.x + copy.rect.width <= view.rect.x,
        "the verbs must not share columns: {view:?} / {copy:?}"
    );
    // Both clauses live on the same painted row, under the block's own gutter.
    assert_eq!(
        view.rect.y, copy.rect.y,
        "the two verbs share the sentence row"
    );
    // And each really sits on the clause it advertises.
    assert_eq!(
        crate::shell::interaction::classify_click(&map, view.rect.x + 1, view.rect.y),
        crate::shell::interaction::ClickTarget::FoldViewLog { message_idx: 0 }
    );
    assert_eq!(
        crate::shell::interaction::classify_click(&map, copy.rect.x + 1, copy.rect.y),
        crate::shell::interaction::ClickTarget::FoldCopyRows { message_idx: 0 }
    );
    assert!(
        grid.contains("view full log"),
        "the block names both verbs in a sentence: {grid}"
    );
    assert!(
        grid.contains("copy hidden"),
        "the block says what `y` copies: {grid}"
    );
}

/// The fold is a **block**: blank row, two annotated rows, blank row, inset two
/// columns from the body it interrupts, and marked with a bounded gutter rather
/// than a track.
///
/// The geometry is asserted rather than eyeballed because every one of those
/// facts is a copy guarantee: the blank rows are what keep a shift-drag over the
/// head or the tail from catching the fold, and the gutter is what keeps the
/// mark out of columns any output row occupies.
#[test]
fn the_fold_is_an_inset_block_with_its_own_bounded_gutter() {
    use nuo_ui_primitives::design::{
        BASH_FOLD_CHROME_ROWS, BASH_FOLD_INSET_COLS, bash_fold_gutter_glyph,
    };

    let stdout = (1..=20)
        .map(|i| format!("line {i}"))
        .collect::<Vec<_>>()
        .join("\n");
    let m = tool_step_structured(
        "execute_command",
        r#"{"command":"cargo build"}"#,
        nuo_protocol::ToolOutput::Shell {
            command: "cargo build".into(),
            stdout,
            stderr: String::new(),
            lines: Vec::new(),
            exit: Some(1),
            truncated: false,
            truncated_note: None,
            termination: nuo_protocol::ShellTermination::Exited,
            detached_job_id: None,
        },
        true,
    );
    let (grid, map) = render_grid_with_map(&m, 80, 24);
    let lines: Vec<&str> = grid.lines().collect();

    let fact_row = lines
        .iter()
        .position(|l| l.contains("lines hidden"))
        .expect("the fold states its count");
    let verb_row = fact_row + 1;
    assert!(
        lines[verb_row].contains("view full log"),
        "the fact and the verbs are two rows, not one: {}",
        lines[verb_row]
    );

    // Inset: the mark and the text both start to the right of the body's own
    // `$`, so the block steps in from the content's left edge.
    let body_col = lines
        .iter()
        .find(|l| l.trim_start().starts_with("$ cargo build"))
        .map(|l| l.find('$').expect("painted prompt"))
        .expect("the body is painted");
    let gutter = bash_fold_gutter_glyph(false);
    assert_eq!(
        lines[fact_row].find(gutter),
        Some(body_col + BASH_FOLD_INSET_COLS),
        "the fold is inset by BASH_FOLD_INSET_COLS from the body:\n{grid}"
    );
    // Both text rows carry the same mark in the same column: they read as one
    // object, which is what a `↳`-style second mark would break.
    assert_eq!(
        lines[verb_row].find(gutter),
        Some(body_col + BASH_FOLD_INSET_COLS)
    );

    // Blank rows above and below: the fold never butts against output.
    assert!(
        lines[fact_row - 1].trim().is_empty(),
        "a blank row precedes the block:\n{grid}"
    );
    assert!(
        lines[verb_row + 1].trim().is_empty(),
        "a blank row follows the block:\n{grid}"
    );
    // Those blank rows are budgeted chrome, so folding still saves rows.
    assert_eq!(
        (fact_row - 1)..=(verb_row + 1),
        (fact_row - 1)..=(fact_row - 1 + BASH_FOLD_CHROME_ROWS - 1),
        "the block occupies exactly BASH_FOLD_CHROME_ROWS rows"
    );

    // The gutter is bounded: no output row carries it.
    for line in &lines {
        if line.contains(gutter) {
            assert!(
                line.contains("lines hidden") || line.contains("view full log"),
                "the gutter mark may only appear on the fold's own rows, found: {line}"
            );
        }
    }

    // And the verbs register on the sentence row, not the fact row.
    for sentinel in [
        nuo_view::model::layout::TOOL_FOLD_BLOCK_IDX,
        nuo_view::model::layout::TOOL_FOLD_COPY_BLOCK_IDX,
    ] {
        let region = map
            .regions()
            .iter()
            .find(|r| r.block_idx == sentinel)
            .expect("each verb owns a region");
        assert_eq!(region.rect.y as usize, verb_row);
    }
}

/// Under width pressure the verb sentence drops whole clauses and never truncates
/// a word, and the count — the one fact the block exists to carry — survives at
/// every width.
#[test]
fn the_fold_keeps_its_count_and_drops_whole_verb_clauses() {
    let stdout = (1..=20)
        .map(|i| format!("line {i}"))
        .collect::<Vec<_>>()
        .join("\n");
    let m = tool_step_structured(
        "execute_command",
        r#"{"command":"cargo build"}"#,
        nuo_protocol::ToolOutput::Shell {
            command: "cargo build".into(),
            stdout,
            stderr: String::new(),
            lines: Vec::new(),
            exit: Some(0),
            truncated: false,
            truncated_note: None,
            termination: nuo_protocol::ShellTermination::Exited,
            detached_job_id: None,
        },
        true,
    );

    // Every width the UI supports, not a hand-picked set: the previous gradient
    // stopped at 44 columns and this test would then have missed the real defect
    // it now pins (a count cut to `12 lines hidde` and a clause cut to
    // `press v view f` below 36 columns).
    for width in nuo_ui_primitives::design::MIN_TERMINAL_COLS..=100 {
        let grid = render_grid(&m, width, 24);
        let rows: Vec<&str> = grid.lines().collect();
        let fact = rows
            .iter()
            .find(|l| l.contains("hidden"))
            .unwrap_or_else(|| panic!("the fold is painted at {width} columns:\n{grid}"));
        let verbs = fact_row_successor(&rows, fact);

        // The count is one of the chosen whole forms, never a fragment.
        assert!(
            ["12 lines hidden (0.1 KB)", "12 lines hidden", "12 hidden"]
                .iter()
                .any(|form| fact.contains(form)),
            "at {width} columns the fact row must carry a whole count, got: {fact}"
        );
        // And nothing on either row ends mid-word: a trailing `(` or a
        // half-written word means a fragment leaked through.
        for row in [fact, verbs] {
            let body = row.trim_end();
            assert!(
                !body.ends_with('(') && !body.ends_with(", press") && !body.ends_with(", v"),
                "at {width} columns a row was cut mid-token: {row}"
            );
        }
    }
}

/// The row painted directly under the fact row (the verb sentence), or `""` when
/// the fact row is the last painted row.
fn fact_row_successor<'a>(rows: &[&'a str], fact: &str) -> &'a str {
    rows.iter()
        .skip_while(|r| **r != fact)
        .nth(1)
        .copied()
        .unwrap_or("")
}

/// A restored transcript carries only the persisted declarative `UiView`
/// (`ToolOutput::View`), never the typed `Shell` payload. The view terminal
/// must paint, fold, footer, and register copy regions exactly like the live
/// typed step — one terminal renderer, not two.
#[test]
fn execute_command_restored_view_renders_like_typed_shell() {
    let stdout = (1..=20)
        .map(|i| format!("line {i}"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut lines = Vec::new();
    for i in 1..=20 {
        lines.push(nuo_protocol::ShellLine {
            stream: nuo_protocol::ShellStream::Out,
            text: format!("line {i}"),
        });
        if i == 1 {
            lines.push(nuo_protocol::ShellLine {
                stream: nuo_protocol::ShellStream::Err,
                text: "warning: b".into(),
            });
        }
    }
    let shell = nuo_protocol::ToolOutput::Shell {
        command: "cargo build".into(),
        stdout,
        stderr: "warning: b".into(),
        lines,
        exit: Some(1),
        truncated: false,
        truncated_note: None,
        termination: nuo_protocol::ShellTermination::Timeout,
        detached_job_id: None,
    };
    let view = shell
        .to_ui_view()
        .expect("shell projects to a terminal view");
    let failed = view.failed;
    let text = shell.to_text();
    let args = r#"{"command":"cargo build"}"#;

    let typed = tool_step_structured("execute_command", args, shell, true);
    let restored = tool_step_structured(
        "execute_command",
        args,
        nuo_protocol::ToolOutput::View { text, view, failed },
        true,
    );

    let (typed_grid, typed_map) = render_grid_with_map(&typed, 80, 30);
    let (restored_grid, restored_map) = render_grid_with_map(&restored, 80, 30);
    assert_eq!(
        restored_grid, typed_grid,
        "restored view terminal drifted from the typed shell rendering"
    );
    assert!(restored_grid.contains("$ cargo build"), "{restored_grid}");
    assert!(restored_grid.contains("lines hidden"), "{restored_grid}");
    assert!(
        restored_grid.contains("terminated — timed out"),
        "{restored_grid}"
    );
    assert_invocation_regions_quote_the_model(&restored, &restored_map);
    assert_eq!(
        typed_map.regions().len(),
        restored_map.regions().len(),
        "restored view must register the same selectable regions"
    );
}

#[test]
fn search_text_expanded_renders_grouped_matches() {
    let m = tool_step_structured(
        "search_text",
        r#"{"query":"foo","path":"src"}"#,
        nuo_protocol::ToolOutput::Matches {
            pattern: "foo".into(),
            lines: vec![
                "src/a.rs:10:let foo = 1;".into(),
                "src/a.rs:22:foo();".into(),
                "src/b.rs:5:foo,".into(),
            ],
        },
        true,
    );
    insta::assert_snapshot!(render_grid(&m, 80, 40));
}

#[test]
fn search_web_expanded_renders_semantic_cards() {
    let view = serde_json::from_value(serde_json::json!({
        "summary": "2 results · DuckDuckGo",
        "fallback": "Search results",
        "root": {
            "id": "results", "type": "list",
            "caption": "Query: rust 1.85 release notes (DuckDuckGo)",
            "items": [
                {
                    "label": "Rust 1.85.0 released | Rust Blog",
                    "badge": "blog.rust-lang.org",
                    "detail": "https://blog.rust-lang.org/2025/02/20/Rust-1.85.0.html\nThe Rust team is happy to announce a new version of Rust, 1.85.0. Rust 2024 edition is now stable!",
                    "intent": {"kind": "open_url", "url": "https://blog.rust-lang.org/2025/02/20/Rust-1.85.0.html"}
                },
                {
                    "label": "What is new in Rust 1.85? - GitHub Discussions",
                    "badge": "github.com",
                    "detail": "https://github.com/rust-lang/rust/discussions/134900\nA summary of major additions including async closures and standard library improvements.",
                    "intent": {"kind": "open_url", "url": "https://github.com/rust-lang/rust/discussions/134900"}
                }
            ]
        }
    })).unwrap();
    let m = tool_step_structured(
        "search_web",
        r#"{"query":"rust 1.85 release notes"}"#,
        nuo_protocol::ToolOutput::view("Search results", view),
        true,
    );
    insta::assert_snapshot!(render_grid(&m, 80, 20));
}

#[test]
fn read_url_expanded_renders_article_reader() {
    let url = "https://blog.rust-lang.org/2025/02/20/Rust-1.85.0.html";
    let view = serde_json::from_value(serde_json::json!({
        "summary": "Announcing Rust 1.85.0 and Rust 2024 (1840 tok)",
        "fallback": "Rust 1.85.0",
        "root": {
            "id": "article", "type": "stack",
            "children": [
                {"id":"origin", "type":"badge", "tone":"warning", "label":"Untrusted external content"},
                {"id":"source", "type":"list", "items":[{"label":url, "intent":{"kind":"open_url", "url":url}}]},
                {"id":"meta", "type":"key_value", "items":[{"key":"Reader", "value":"Jina"}, {"key":"Tokens", "value":"1840"}]},
                {"id":"body", "type":"markdown", "content":"# Announcing Rust 1.85.0 and Rust 2024\n\nThe Rust team is happy to announce a new version of Rust, 1.85.0.\n\n## Stabilized Features\n\n- Async closures (`async || { ... }`)\n- Naked functions\n\n```rust\nasync fn test() {}\n```"}
            ]
        }
    })).unwrap();
    let m = tool_step_structured(
        "read_url",
        r#"{"url":"https://blog.rust-lang.org/2025/02/20/Rust-1.85.0.html"}"#,
        nuo_protocol::ToolOutput::view("Rust 1.85.0", view),
        true,
    );
    insta::assert_snapshot!(render_grid(&m, 80, 20));
}

#[test]
fn typed_web_results_preserve_content_and_source_across_replay() {
    let url = "https://example.org/article";
    for output in [
        nuo_protocol::ToolOutput::WebArticle {
            url: url.into(),
            title: Some("Article".into()),
            domain: "example.org".into(),
            markdown: "Source content".into(),
            reader: "Reader".into(),
            tokens: 30,
            truncated: false,
        },
        nuo_protocol::ToolOutput::WebSearch {
            query: "example".into(),
            provider: "Search".into(),
            results: vec![nuo_protocol::WebSearchHit {
                url: url.into(),
                title: "Article".into(),
                domain: "example.org".into(),
                snippet: "Source content".into(),
            }],
            truncated: false,
        },
    ] {
        let restored =
            nuo_protocol::ToolOutput::view(output.to_text(), output.to_ui_view().unwrap());
        let render =
            |result| render_grid(&tool_step_structured("custom", "{}", result, true), 80, 20);
        let live = render(output);
        assert!(live.contains(url));
        assert!(live.contains("Source content"));
        assert_eq!(live, render(restored));
    }
}

#[test]
fn edit_text_expanded_renders_diff() {
    let m = tool_step_structured(
        "edit_text",
        r#"{"path":"a.rs","old_string":"let x = 1;","new_string":"let x = 2;"}"#,
        nuo_protocol::ToolOutput::Patch {
            path: "a.rs".into(),
            op: nuo_protocol::PatchOp::Edit,
            old: "let x = 1;".into(),
            new: "let x = 2;".into(),
            start_line: 0,
            warnings: Vec::new(),
        },
        true,
    );
    insta::assert_snapshot!(render_grid(&m, 80, 30));
}

#[test]
fn edit_text_prose_diff_suppresses_noisy_word_highlights() {
    let old = "Because the frame is a pure function of state, anything that changes state — a streamed token, a permission request, a mouse drag — shows up on the very next frame with no manual invalidation.";
    let new = "Because the frame is a pure function of state, diff compares the back grid against the front grid and walks only the dirty rows from each row's dirty column.";
    let args = serde_json::json!({
        "path": "docs/explanation/tui.md",
        "old_string": old,
        "new_string": new,
    })
    .to_string();
    let m = tool_step_structured(
        "edit_text",
        &args,
        nuo_protocol::ToolOutput::Patch {
            path: "docs/explanation/tui.md".into(),
            op: nuo_protocol::PatchOp::Edit,
            old: old.into(),
            new: new.into(),
            start_line: 0,
            warnings: Vec::new(),
        },
        true,
    );
    insta::assert_snapshot!(render_grid(&m, 100, 30));
}

#[test]
fn edit_text_multihunk_interleaves_changes() {
    // Two separated single-token edits: the LCS diff must interleave
    // context/remove/add per hunk rather than all-remove-then-all-add.
    let old = "fn one() {\n    return 1;\n}\n\nfn two() {\n    return 2;\n}\n";
    let new = "fn one() {\n    return 10;\n}\n\nfn two() {\n    return 20;\n}\n";
    let args = serde_json::json!({"path":"a.rs","old_string":old,"new_string":new}).to_string();
    let m = tool_step_structured(
        "edit_text",
        &args,
        nuo_protocol::ToolOutput::Patch {
            path: "a.rs".into(),
            op: nuo_protocol::PatchOp::Edit,
            old: old.into(),
            new: new.into(),
            start_line: 0,
            warnings: Vec::new(),
        },
        true,
    );
    insta::assert_snapshot!(render_grid(&m, 80, 40));
}

#[test]
fn edit_text_distant_changes_render_explicit_hunks() {
    // Two changes separated by 10 context lines become two explicit hunks.
    // Each hunk owns a standard @@ range header; omitted source is represented
    // by the gap between hunks rather than a synthetic ellipsis row.
    let old = concat!(
        "line  1\nline  2\nCHANGE\n",
        "line  4\nline  5\nline  6\nline  7\nline  8\nline  9\n",
        "line 10\nline 11\nline 12\nline 13\n",
        "CHANGE\nline 15\nline 16\n",
    );
    let new = concat!(
        "line  1\nline  2\nchange\n",
        "line  4\nline  5\nline  6\nline  7\nline  8\nline  9\n",
        "line 10\nline 11\nline 12\nline 13\n",
        "change\nline 15\nline 16\n",
    );
    let args = format!(
        r#"{{"path":"a.rs","old_string":{},"new_string":{}}}"#,
        serde_json::to_string(old).unwrap(),
        serde_json::to_string(new).unwrap(),
    );
    let m = tool_step_structured(
        "edit_text",
        &args,
        nuo_protocol::ToolOutput::Patch {
            path: "a.rs".into(),
            op: nuo_protocol::PatchOp::Edit,
            old: old.into(),
            new: new.into(),
            start_line: 0,
            warnings: Vec::new(),
        },
        true,
    );
    insta::assert_snapshot!(render_grid(&m, 80, 40));
}

/// A `find_files` step groups entries sharing a directory under one title band,
/// so the shared prefix is not repeated on every row (the 27-ADR case).
#[test]
fn find_files_expanded_groups_entries_under_directory_titles() {
    let m = tool_step_structured(
        "find_files",
        r#"{"patterns":["*.md"],"path":"."}"#,
        nuo_protocol::ToolOutput::Listing {
            entries: vec![
                "docs/adr/0001-x.md".into(),
                "docs/adr/0002-y.md".into(),
                "src/main.rs".into(),
            ],
            total: Some(3),
            truncated: false,
            hint: None,
        },
        true,
    );
    let grid = render_grid(&m, 80, 30);

    assert!(
        grid.lines()
            .next()
            .is_some_and(|row| row.contains("3 entries"))
            && grid.matches("3 entries").count() == 1,
        "the header alone owns the result count: {grid}"
    );
    assert!(grid.contains("docs/adr/"), "directory title band: {grid}");
    assert!(
        grid.contains("0001-x.md") && grid.contains("0002-y.md"),
        "leaf names render under the title: {grid}"
    );
    assert!(grid.contains("main.rs"), "root-level leaf renders: {grid}");
    assert_eq!(
        grid.matches("docs/adr/").count(),
        1,
        "the directory prefix appears once as a title, not per row: {grid}"
    );
}

#[test]
fn execute_command_running_streams_live_preview() {
    // A long-running command mid-stream: status is still Running (header
    // shows a steady `info` accent) but partial stdout already shows under the
    // header via the structured Shell, instead of freezing on a spinner.
    let m = tool_step_streaming(
        "execute_command",
        r#"{"command":"cargo build"}"#,
        nuo_protocol::ToolOutput::Shell {
            command: "cargo build".into(),
            stdout: "Compiling graticule v0.1.0\nCompiling nuo v0.1.0".into(),
            stderr: String::new(),
            lines: Vec::new(),
            exit: None,
            truncated: false,
            truncated_note: None,
            termination: nuo_protocol::ShellTermination::Exited,
            detached_job_id: None,
        },
        false,
    );
    insta::assert_snapshot!(render_grid(&m, 80, 24));
}

#[test]
fn edit_text_diff_renders_from_structured_patch() {
    // The diff now comes from the ToolOutput::Patch payload (old/new), not
    // from re-parsing the tool arguments.
    let m = tool_step_structured(
        "edit_text",
        r#"{"path":"a.rs","old_string":"let x = 1;","new_string":"let x = 2;"}"#,
        nuo_protocol::ToolOutput::Patch {
            path: "a.rs".into(),
            op: nuo_protocol::PatchOp::Edit,
            old: "let x = 1;".into(),
            new: "let x = 2;".into(),
            start_line: 0,
            warnings: Vec::new(),
        },
        true,
    );
    insta::assert_snapshot!(render_grid(&m, 80, 30));
}

#[test]
fn edit_text_diff_renders_with_explicit_start_line() {
    let m = tool_step_structured(
        "edit_text",
        r#"{"path":"a.rs","old_string":"let x = 1;","new_string":"let x = 2;"}"#,
        nuo_protocol::ToolOutput::Patch {
            path: "a.rs".into(),
            op: nuo_protocol::PatchOp::Edit,
            old: "let x = 1;".into(),
            new: "let x = 2;".into(),
            start_line: 42,
            warnings: Vec::new(),
        },
        true,
    );
    let rendered = render_grid(&m, 80, 30);
    assert!(
        rendered.contains("@@ -42 +42 @@"),
        "Hunk header must use start_line 42:\n{rendered}"
    );
    assert!(
        rendered.contains("42   - let x = 1;"),
        "Removed line must show line 42:\n{rendered}"
    );
    assert!(
        rendered.contains("42+ let x = 2;"),
        "Added line must show line 42:\n{rendered}"
    );
    assert!(
        !rendered.contains("@@ -1 +1 @@"),
        "Must not use line 1:\n{rendered}"
    );
}

#[test]
fn failed_edit_renders_error_instead_of_intended_diff() {
    let m = tool_step_structured(
        "edit_text",
        r#"{"path":"a.rs","old_string":"let x = 1;","new_string":"let x = 2;"}"#,
        nuo_protocol::ToolOutput::Error {
            message: "old_string was not found".into(),
            detail: Some("The file changed before the edit ran.".into()),
        },
        true,
    );
    let rendered = render_grid(&m, 80, 30);

    assert!(rendered.contains("old_string was not found"));
    assert!(rendered.contains("failed"));
    assert!(rendered.contains("The file changed before the edit ran."));
    assert!(!rendered.contains("- let x = 1;"));
    assert!(!rendered.contains("+ let x = 2;"));
}

#[test]
fn write_file_expanded_renders_diff_with_additions() {
    let m = tool_step_structured(
        "write_file",
        r#"{"path":"src/lib.rs","content":"pub fn hello() -> &'static str {\n    \"world\"\n}"}"#,
        nuo_protocol::ToolOutput::Patch {
            path: "src/lib.rs".into(),
            op: nuo_protocol::PatchOp::Create,
            old: String::new(),
            new: "pub fn hello() -> &'static str {\n    \"world\"\n}".into(),
            start_line: 0,
            warnings: vec!["non-blocking syntax diagnostic: example warning".into()],
        },
        true,
    );
    let rendered = render_grid(&m, 80, 20);

    assert!(rendered.contains("Warning: non-blocking syntax diagnostic: example warning"));
    assert!(rendered.contains("src/lib.rs (created)"));
    assert!(rendered.contains("+ pub fn hello() -> &'static str {"));
    assert!(rendered.contains("+     \"world\""));
    assert!(rendered.contains("+ }"));
    assert!(rendered.contains("@@ -0,0 +1,3 @@"));
    // Every added line has the green diff_add_bg (#121F16) across its full row width.
    assert!(rendered.contains("#121F16"));
}

// Tool-step batch spacing
//
// Known same-turn tool steps stack flush regardless of disclosure state. The
// first tests also lock the compatibility behavior for legacy messages whose
// turn is unknown: adjacent collapsed headers remain compact, while an
// expanded legacy body keeps one separator before the next header. These tests
// render the full transcript (`draw_transcript`, which owns the boundary) so
// the single-step `render_grid` helper cannot mask layout behavior.

#[test]
fn ask_user_expanded_renders_question_answer_pairs() {
    let arguments = serde_json::json!({
        "questions": [
            {
                "header": "Scope",
                "question": "How large should the refactor be?",
                "options": [
                    { "label": "Rework the whole telemetry modal" },
                    { "label": "Keep it minimal" }
                ]
            },
            {
                "header": "Layout",
                "question": "Which layout pieces?",
                "options": [
                    { "label": "Vertical stepper" },
                    { "label": "Delta column" },
                    { "label": "Both" }
                ],
                "multi_select": true
            }
        ]
    })
    .to_string();
    // The harness serializes the selection as a JSON array-of-arrays; the second
    // question is multi-select, so its inner array holds two labels.
    let answer = serde_json::json!([
        ["Rework the whole telemetry modal"],
        ["Vertical stepper", "Delta column"]
    ])
    .to_string();
    let parsed_args: serde_json::Value = serde_json::from_str(&arguments).unwrap();
    let questions: Vec<nuo_protocol::UserQuestion> =
        serde_json::from_value(parsed_args["questions"].clone()).unwrap();
    let answers: Vec<Vec<String>> = serde_json::from_str(&answer).unwrap();
    let text = format!("User answered the question(s). Selected option labels:\n{answer}");
    let view = nuo_protocol::user_question_view(&questions, Some(&answers), text.clone());
    let m = tool_step_structured(
        "ask_user",
        &arguments,
        nuo_protocol::ToolOutput::view(text, view),
        true,
    );
    insta::assert_snapshot!(render_grid(&m, 80, 14));
}

#[test]
fn ask_user_expanded_cancelled_renders_no_answer() {
    let arguments = serde_json::json!({
        "questions": [
            {
                "question": "Proceed with the risky path?",
                "options": [ { "label": "Yes" }, { "label": "No" } ]
            }
        ]
    })
    .to_string();
    let parsed_args: serde_json::Value = serde_json::from_str(&arguments).unwrap();
    let questions: Vec<nuo_protocol::UserQuestion> =
        serde_json::from_value(parsed_args["questions"].clone()).unwrap();
    let text = "User cancelled the question; no answer was provided.".to_string();
    let view = nuo_protocol::user_question_view(&questions, None, text.clone());
    let m = tool_step_structured(
        "ask_user",
        &arguments,
        nuo_protocol::ToolOutput::view(text, view),
        true,
    );
    insta::assert_snapshot!(render_grid(&m, 80, 8));
}

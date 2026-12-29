# TUI Interaction Reference

Factual reference for how the Nuo shell (`nuo::shell`) turns terminal input into state changes and repaints: the event pipeline, the routing path, and the hit-testing registry.

---

## 1. The Pipeline

Input flows through one directional path, from the reader thread to the frame draw:

```text
InputReader thread ─► mpsc channel ─► run_app_loop (batch)
   ─► sgr guard ─► component_input::route (component-local first)
   ─► input::route_event  ─► InputAction
   ─► actions::dispatch_action ─► ActionFlow
   ─► apply::apply (sole App writer)
   ─► render_frame (compose + mount hit rects)
```

| Stage | Symbol | Module |
| :--- | :--- | :--- |
| Reader thread | `InputReader::spawn` | `event_loop/input_reader.rs` |
| Main loop | `run_app_loop` | `event_loop/mod.rs` |
| Too-small freeze | `below_minimum` guard | `event_loop/mod.rs` |
| Mutation drain | `apply::apply` | `event_loop/apply.rs` |
| Event handler | `process_one_event` | `event_loop/mod.rs` |
| Family classification | `input::event_family` | `input/router.rs` |
| Component-local first | `component_input::route` | `event_loop/component_input.rs` |
| Router entry | `input::route_event` → `InputAction` | `input/router.rs`, `input/action.rs` |
| Action dispatch | `actions::dispatch_action` → `ActionFlow` | `event_loop/actions.rs` |
| Frame draw | `render_frame` → `compose_frame` | `event_loop/render.rs` |

The `apply` pass is the **sole writer** of `App` state. Events never mutate the app directly; they are classified, routed, dispatched into an action, and only then applied.

---

## 2. Event Routing

1. **Family classification.** `input::event_family` maps a raw event to a UI family (composer, transcript, sheet, completion). The keyboard path is resolved through `ComponentTree::keyboard_path_for(family)`.
2. **Component-local first.** `component_input::route` gives dropdowns, provider-delete confirmation, and composer selection a chance to consume the event before global routing.
3. **Global routing.** `input::route_event` produces an `InputAction`, consulting the routing context: the active overlay/sheet, the current scene, key overrides, and which **peer focus plane** owns the keyboard.
4. **Dispatch.** `actions::dispatch_action` maps the action to an `ActionFlow` (the outcome: consumed, bubbled, or a mutation).

Key contexts (`ModalKeys`, `SheetKeys`, `SceneKeys`, `EditBuffer`) select which keymap applies for the current surface.

### Peer focus planes

A chat scene hosts two coequal surfaces, and exactly one owns the keyboard:

| Plane | Owner | Keys |
| --- | --- | --- |
| `Composer` | the draft input | printable text, caret motion, readline chords, completion, `Enter` send |
| `Transcript` | inspection | `↑`/`↓` and page keys scroll; a highlighted entry also accepts `Space` activate, `y` copy, `Shift-y` diagnostic, `v` view full log |

The state is one value (`crate::shell::focus::Focus`) carrying the plane plus the transcript's sub-state (`Browse` or `Entry(target)`). Transitioning:

| Gesture | Effect |
| --- | --- |
| `Shift-Tab` | crosses to the other plane (an involution: the same press returns, restoring the highlighted entry) |
| `Ctrl+P` / `Ctrl+N` | walk the entry highlight; at either end with nothing left to scroll, `Ctrl+N` crosses back to the composer |
| click into the transcript / a step summary | enters the transcript plane (browse / entry) |
| click into the input box | enters the composer plane |
| `Esc` | **never crosses planes**: it dismisses a completion, interrupts the running round, or is spent |

A printable key pressed while the transcript owns the keyboard is inert — it is never inserted into a draft the user is not looking at.

#### How the crossing reads on screen

Both planes announce ownership in the **background** channel, because exactly one of them owns the keyboard (`[INV-FOCUS-04]`). They differ in *scale*, not in channel: the composer's panel is a four-row block, the transcript plane owns the whole frame, so the transcript's step is small and the cue is carried by area.

| Plane state | Cue |
| --- | --- |
| `Composer` | the input panel is lit (`input_surface()`); the frame stays on the page tone |
| `Transcript(Browse)` | the **focus lift**: every background of the frame raised one quiet step (`Theme::frame_lifted()`, the effective tone from `focus_lift()`) |
| `Transcript(Entry)` | the lift, plus one **marker vertical bar** in the highlighted entry's gutter (`Theme::entry_marker_glyph()` in `entry_marker_style()`) |

Three properties are load-bearing:

- **Area, not edges.** The cue covers every column the reader is reading. An earlier rail tinted only the two gutter columns, so the pane announced itself at its extremes and nowhere in the middle.
- **The frame, not the transcript band.** A focus state is a property of the *screen*. Lifting only `transcript_area` left the head band and the footer stack on the old page tone, so one screen carried three page levels and two full-width hard edges with nothing to explain them — and the composer panel (`input_surface_inactive()`, the low chrome rung) ended up only a few units above the stretched page — nearly fused with the body directly above it instead of standing off it at the rung the palette gave it. The lift therefore moves every background the frame paints, and the composer's active/inactive pair keeps its exact rung against the page actually on screen.
- **The row is never repainted.** A header row's tone is the disclosure × lifecycle × interaction composition, and painting a background under it inverted the running hue and the collapsed muted rung the renderers had resolved on purpose — the pointed-at entry became a highlighted component instead of part of a live surface. The marker is a quiet vertical bar (`▎`) in the gutter, so the row keeps its composition and nothing needs contrast re-seating.

Both cues are zero-layout: the lift adds no row and moves no column, the marker lives in reserved gutter columns, so crossing never reflows the pane.

The lift is a **theme** fact rather than a post-pass: `begin_stage_frame` resolves one `FramePaint` from the *base* palette (asking it once — the same headroom walk that decides *whether* a lift is possible produces its magnitude) and paints the frame surface, the head band, the body and the footer stack through it. Everything the shell draws into the same frame afterwards — the composer, the model bar, the find bar, the completion popup, the permission sheet and the other interaction sheets, the overlay family, the provider-delete confirm, the toasts — is handed that same contract (`StageRender::paint`), so one page tone is a property of the frame rather than a rule each call site has to remember. Both cue painters are methods on the contract (`FramePaint::paint_cue`, `FramePaint::paint_entry_marker`) rather than free functions taking a bare `&Theme`: the "paint the cue from the palette" mistake does not typecheck. The lift is additive and background-only — every background shifts by the page's delta, no foreground moves — so each band keeps its exact separation from the page.

Whether a palette can carry the lift is **measured**, not declared: `has_focus_lift()` requires an RGB page and channel headroom above every band the frame builds, and the declared tone is scaled back to the largest step the palette can absorb. A palette with no honest step (ANSI-16 / VT100's `Reset` page, or one whose bands sit at a channel limit) takes the rail fallback — the largest region those profiles can afford to tint. On `Structured` (VT100 / monochrome) the fallback and the marker both degrade to reverse video, the archetype's only background vocabulary.

The marker is **not** `selected_bg`: "the keyboard is on this entry" must never read as "this text is selected".

---

## 3. Hit Testing

Clicks resolve through a geometry registry rather than ad-hoc rect comparisons:

- **Footer rows** are recorded as `(FooterRowId, Rect)` by the declarative footer stack (`crates/nuo-view/src/footer_stack.rs`); the event loop resolves a click by looking the id up (`rect_of`).
- **Transcript content** is recorded in a `LayoutMap` (`crates/nuo-view/src/model/layout.rs`) built during render.
- **Every interactive target** is mounted as a `UiKey` (from `src/shell/ui.rs`) into the `ComponentTree`, then hit-tested on click.

Because the same render pass both paints and registers hit rects, a click and the pixels it lands on can never disagree.

An open overlay mounts as a pointer **barrier**: it blocks every point of every layer beneath it, inside its panel or not. So its layer is its modality ( `[INV-SURFACE-11]`): a thread dialog sits under the tab strip, which therefore stays clickable, and an app dialog sits over it. The recess (dim) covers exactly what the overlay blocks, so the strip keeps full contrast above a thread dialog.

---

## 4. Mutation Vocabulary

Applied changes are described as typed mutations (`AppMutation`, with `Buffer`, `TranscriptEdit`, `ChromeEdit`, and `CompletionSignal` variants) in `src/shell/event_loop/mutations.rs`. Coordination state that must *not* be mirrored into the app — dirty flags, the viewed session id, and responding state — lives in a separate `UiRuntime` (`src/shell/event_loop/runtime.rs`).

---

## 5. Per-Frame Reconciliation

After applying mutations, each frame reconciles derived state before drawing: request surfaces, toast timers, transcripts and session sync, navigation signals, and completion signals. The engine then diffs the retained cell grid, so only dirty lines are repainted.

### Agent requests

Permission, question and stdin requests are queued with the **thread** whose agent raised them (`app::asks::ThreadAsks`). Each frame mounts the front request of the active tab's thread into the composer slot, and nothing on a Dashboard or Settings tab. A request in any other thread marks that thread's tab `Attention` instead of taking the foreground. Rejecting a permission settles that thread's batch only. A question left with its thread keeps its in-progress answer until the thread is viewed again. A stdin prompt left with its thread unmounts without handing back its stash, because the tab hand-off already parked that thread's draft.

### Thought disclosure

Thought rows start collapsed unless you change the global default in Settings → Components.
Click a Thought header or focus it and press Enter or Space to toggle it. That choice also sets
the default for future Thoughts in this thread. Other rows keep their current state.

The CLI saves the preference and individual row states locally across restarts. It records round
and turn numbers and disclosure flags only. Tool cards and nested subagent views have separate controls.

### Unsent drafts

A draft belongs to the **thread** it was typed into, not to the tab showing it. `ComposerState::draft_thread` records which thread currently owns the composer buffer, and `App::hand_composer_to_current_thread` is the one hand-off protocol: park the departing thread's draft in the per-thread ledger, install the arriving thread's. It runs on tab activation, tab replacement, tab close, scene entry, the viewed-session change hook, the boot hand-off, and the exit seal — so a switch, a re-attach, opening a Blank Tab (`Alt-t`), or a process restart cannot lose it.

Parking is a **signal comparison**, not a copy: an unchanged draft (same text hash, caret, view offset, and attachment shape) is never cloned and never written. Transitions park synchronously; a one-second tick covers a crash mid-sentence. Drafts live under `$XDG_STATE_HOME/nuo-cli/drafts/`, one JSON file per thread, and a thread holding a draft is **not** empty, so a fresh-thread trigger or `/threads` cannot recycle it. While `↑`/`↓` recall, <kbd>Ctrl-R</kbd> search or a stdin prompt borrows the composer line, the thread's draft is the stash (`stashed_draft`), and a transition or the autosave tick parks that, never the borrowed row. Typed stdin, which may be a password, is never written to the draft ledger ( `[INV-ASK-02]`).

---

## 6. Action Permissibility in Running State ( `[INV-TUI-RUNNING-02]`)

When a component, task, or agent turn is actively executing, user actions are strictly partitioned into three orthogonal categories rather than subjected to a blanket lock:

1. **Mutating Actions (Guarded)**: Trigger messages that would re-submit commands, mutate parameters, or spawn concurrent duplicates are intercepted at the TEA `update(msg)` layer and safely consumed as no-ops (`ActionStatus::is_actionable() == false`).
2. **Observational Actions (Unconditionally Open)**: Read-only inspection—toggling disclosure expansion, scrolling log viewports, selecting text ranges, copying stdout diagnostics, and navigating step cards—remains 100% operational with full foreground text contrast.
3. **Control Actions (Promoted Salience)**: Cancellation and steering affordances (e.g. <kbd>Esc</kbd> interrupts, `Alt+S` steer now) are maintained with high visual and keyboard priority.

---

## 7. The Command Palette

<kbd>Alt-k</kbd> opens the palette from any scene, including over an open dialog. It lists what you can do *where you are*:

| Group | Contents | Shown when |
|---|---|---|
| *Dialog name* | The verbs of the dialog under the palette (e.g. **Models**: use, favorite, block, refresh) | the palette was opened over that dialog |
| *Scene name* | The current scene's verbs (e.g. **Diff viewer**: next file, mark reviewed) | no dialog is open |
| *Narrower group* | The scene's verbs that act on the object under the cursor rather than on the scene (e.g. **Entry**: highlight, expand, copy, jump) | the scene declares one |
| Recent | Up to five entries you ran recently | you have run something before |
| Tabs | Every other open tab, with its <kbd>Alt-N</kbd> chord | more than one tab is open |
| Go to  Session  Actions  App | Destinations and global commands | always |

Each row shows the key that runs the same verb without the palette. That key reflects your `[keybindings]` remaps, and a test resolves every advertised key through the real router. The key column carries keys and nothing else: an entry that applies here but cannot run right now (*Interrupt* while idle, *Copy entry* with nothing highlighted) keeps its key, dimmed, so the chord is still learned, and states why once in the line under the list. Pressing <kbd>Enter</kbd> on it repeats the reason and leaves the palette open.

A narrower group's heading carries its precondition for every row in it: **Entry** exists because those verbs need a highlighted transcript entry, so no row repeats that. The rule that decides which verbs belong together lives in `palette::verbs` (`VerbGroup`), beside the verbs themselves, and the Help manual tab reads the same groups.

The palette says each thing once. The sigil legend appears in the empty query field and nowhere else; the footer keeps only what the modal itself does (`↑↓` move, `Enter` run, `Esc` close). A danger word (`caution`, `danger`) sits in a fixed slot beside the key column, so those tokens stack down one column instead of trailing each title to wherever it happens to end. The key column is the last thing to lose a column: a long title elides first, and on a terminal too short for query, rule, and list the rule goes before the rows do.

Typing filters by fuzzy match on the title and highlights the matched letters. Aliases such as `/stats` also match. A leading sigil narrows the search. On a narrow terminal the legend drops whole rather than clipping a word:

| Sigil | Searches |
|---|---|
| `:` | only this dialog's or scene's verbs |
| `@` | only places: tabs and destinations |
| `>` | only actions, never places |

Running an entry closes the palette and dispatches the exact action its key would. Dialog verbs therefore act on the dialog's highlighted row.

---

## 8. Blank Tab & Vim-Style Help Tab

### Blank Tab (`SceneKind::Blank`)

Bare `nuo` launch, `+` / <kbd>Alt-t</kbd>, and closing the last tab (<kbd>Alt-w</kbd>) open a browser-style Blank Tab (`TabKind::Blank(u64)`). Beneath the wordmark sit four launch options mounted as `UiKey::BlankOption(0..4)`:

1. **Start conversation**: launches a fresh thread reusing the last saved conversation mode (`$XDG_STATE_HOME/nuo-cli/last_conversation.json` — agent/role, multi-agent room config, `unattended`/`confined` posture, and workspace requirement). When the saved mode requires a workspace, it binds to the CLI startup workspace (`project_scope`); otherwise it launches unbound.
2. **Threads**: opens the Threads picker (`DialogKind::Threads`), querying saved threads over the session-free control plane when no thread is subscribed yet.
3. **Settings**: replaces the Blank Tab with (or focuses) `TabKind::Settings`.
4. **Help**: replaces the Blank Tab with (or focuses) `TabKind::Help`.

Navigate with `↑`/`↓` (`k`/`j`), activate with `Enter`/`Space` or `1`..`4`, or click any option row directly.

### Vim-Style Hyperlinked Help Tab (`SceneKind::Help`)

All Help entry points (<kbd>F1</kbd>, <kbd>Alt-h</kbd>, Blank Tab `Help`, bottom client bar `F1 Help`, and the command palette) unify on the single `TabKind::Help` tab. The manual parses inline Vim-style markup (`*tag*` anchors, `|link|` jumps, `` `code` `` spans) and projects live keybindings and slash commands directly from the registries so user remaps stay accurate.

| Gesture | Effect |
| :--- | :--- |
| `Tab` / `l` / `→` and `Shift-Tab` / `h` / `←` | Move focus across `|link|` hyperlinks |
| `Enter` / `Ctrl-]` / click (`UiKey::HelpLink`) | Jump to the target `*tag*` and push the current position onto the jump stack |
| `Ctrl-o` / `Ctrl-t` / `Backspace` / `Alt-[` | Jump back through the tag history stack |
| `]` / `Alt-]` | Jump forward through the tag history stack |
| `j`/`k`, `↑`/`↓`, `PgUp`/`PgDn`, `Ctrl-u`/`Ctrl-d`, `g`/`G` | Scroll the manual |
| `/` then query, `n` / `N` | Live case-insensitive search and match stepping |
| `Esc` / `q` / `F1` | Clear active search, or close the Help tab and return to the previous tab |

---

## 9. Further Reading

- [Terminal Shortcuts, Escape Sequences, and Host Conflicts](../../explanation/terminal-shortcuts-and-conflicts.md): Design trade-offs, POSIX collisions, and emulator setup.
- [Layout Reference](layout.md): Viewport bands and design tokens.
- [Modals Reference](modals.md): Overlay sizing presets and modal lifecycles.

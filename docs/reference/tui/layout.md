# TUI Layout Reference

Factual reference for how the Nuo shell (`nuo::shell`) divides the terminal viewport vertically, the identity of each chrome band, and the design tokens (`crates/nuo-ui-primitives/src/design.rs`) that size them.

This page is the review anchor cited by `crates/nuo-view/src/footer_stack.rs` (the "flush-ness" of footer rows) — when a token changes, this page must be re-reviewed.

---

## 1. Vertical Band Composition

Every full-screen scene is composed on the single shared skeleton in
`nuo_view::scene_frame::draw_scene_frame`. A scene hands the skeleton its head
projection (`SceneHead`: TabBar + SceneBar) and the height of its own footer
band, then paints only the body (and whatever its footer band holds). No scene
splits the terminal itself.

The skeleton starts the head band at the terminal's top edge — there is no
top margin above the TabBar — and reserves the terminal's last row for the
global client bar (`VIEWPORT_BOTTOM_MARGIN`), so a scene footer ends flush
above that row. This holds on every tab including the browser-style Blank Tab
(`SceneKind::Blank`, `TabKind::Blank(u64)`), which renders a real `new tab` pill
in the TabBar on row 0 and its SceneBar on row 1.
`viewport_rect` (with its `VIEWPORT_TOP_MARGIN`) belongs to floating surfaces
(modals, completion menus), never to a scene layout.

The shell composes the tab and scene bars, content, scene footer and one global client row in `event_loop/render.rs`.

```text
┌────────────────────────────────────────────────────────────────────┐
│ Refactor DB   Fix Auth   dashboard                                 │   ◄ 1  TabBar (flush to both edges)
├────────────────────────────────────────────────────────────────────┤
│  DEVELOPER  auto  open  Fix retry logic in auth      ~/projects/nuo│   ◄ 2  SceneBar
├────────────────────────────────────────────────────────────────────┤
│                                                                    │
│              ▾ tool:search_text "query" (12 matches)               │   ◄ 3  StickyAnchor
│                                                                    │
│                    Polymorphic Content Viewport                    │   ◄ 4  Content Body
│             (thread transcript  dashboard  settings)               │
│                                                                    │
├────────────────────────────────────────────────────────────────────┤
│[2 queued]  ● responding  [12s]                    Esc Esc interrupt│   ◄ 5  ActivityStrip
├────────────────────────────────────────────────────────────────────┤
│› What is the next step in the refactor?                            │   ◄ 6  Composer
├────────────────────────────────────────────────────────────────────┤
│20.2k (8%)                               deepseek-chat max @deepseek│   ◄ 7  ModelBar
│  ● Local                         Alt-k Commands  [!1]  F1 Help     │   ◄ 8  Client bar
└────────────────────────────────────────────────────────────────────┘
```

| # | Band | Rows | Module | Identifier |
| :--- | :--- | :--- | :--- | :--- |
| 1 | TabBar | 1 | `view_header.rs` | `draw_tab_bar` |
| 2 | SceneBar | 1 | `view_header.rs` | `draw_scene_bar` |
| 3 | StickyAnchor | 1 (overlay, only when scrolled) | `disclosure/renderers/sticky.rs` | `draw_sticky_anchor_if_needed` |
| 4 | Content Body | `Constraint::Min(0)` (adaptive) | `render/mod.rs` | transcript / hero / desk |
| 5 | ActivityStrip | ≤ 1 | `chrome/activity_strip.rs` | `draw_activity_strip` |
| 6 | Composer | adaptive (min 4) | `composer.rs` | `draw_composer` |
| 7 | ModelBar | 1 | `chrome/model_bar.rs` | `draw_model_bar` |
| 8 | Client bar | 1 | `event_loop/render/client_bar.rs` | `draw` |

The last row shows Local or Remote, the current server or reconnect phase, and DEV in an isolated sandbox. It reads the existing connection state without polling. The right side uses the active command palette and help bindings. Narrow terminals drop labels before shortcuts. Click the amber unread badge to review notices. The badge appears when unread notices include a warning or error. Individual errors retain their severity color.

The head band is a **single shared chrome slot** (`PAGE_HEADER_ROWS = 2` `[INV-HEAD-09]`) whose two tiers are uniform across every scene: `TabBar` and `SceneBar`. Both header and footer rows are placed by layout split; a hidden row is height 0 and its space collapses, moving the rows below it up.

---

## 2. Head Band Tiers

The head band carries two universal tiers. It is a sibling of the content body, not nested inside it, so it replaces the viewport's top margin rather than occupying content rows. The two tiers exhibit discrete in-family micro-elevation backgrounds rather than sharing a flat identical fill:

| Tier | Rows | Domain | Background Token | Left content | Right content |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **TabBar** | 1 | Client | `theme.tabbar_bg()` | Tabs, overflow navigation and new tab | Remaining space for tabs |
| **SceneBar** | 1 | Scene | `theme.scenebar_bg()` (~3.5% dark / ~3.0% light offset) | **Thread**: staffed role token (`DEVELOPER` brand bold on chromatic surfaces, `[DEVELOPER]` on framed fallback `[INV-HEAD-11]`), silent-by-default posture tokens (`auto`, `open`), then anchor-stable title slot (silent while untitled, bold authentic `<title>` once present `[INV-HEAD-12]`). **Non-thread**: scene label + domain context | **Thread**: tilde-shortened workspace path, right-anchored and shrinkable. **Non-thread**: drill-in breadcrumb stack (`‹ thread › subagent #1 › diff`) |

The TabBar is always present when a head exists; the SceneBar is universal across all scene kinds — including `Thread` (single-row consolidated governance + title + workspace), `Help` (which displays the active Vim `*tag*` jump trail), and **command log**, where it names `log` and then the invocation being read (`$ cargo build`), its scope (`full` / `hidden`) and its outcome when the process failed. The **Blank Tab** (`SceneKind::Blank`) uses the same two tiers: its TabBar shows a `new tab` pill and its SceneBar names `new tab` alongside the CLI startup workspace path. Every scene shares the exact same 2-row head height, eliminating vertical layout jumps across tab switches.

Scene kinds are a closed set of peer workspaces (`Thread`, `Blank`, `Dashboard`, `Settings`, `Help`), one delegated chat scene (`Subagent`), one reading surface per transcript step (`CommandLog`), and one viewer (`Diff`). `Help` is the unified Vim-style hyperlinked reference manual tab (`*tag*` anchors and `|link|` jumps). `CommandLog` is a *reading* of one transcript step, so it belongs to the thread tab that owns the step and pushes onto that tab's own scene stack. `Blank` follows the browser New Tab lifecycle: bare `nuo` launch, clicking `+` / pressing `Alt-t`, and closing the last tab (`Alt-w`) all land on a `TabKind::Blank(u64)` tab (the strip is never empty, and closing the sole Blank Tab keeps a clean Blank Tab instead of exiting). Choosing an option on a Blank Tab replaces it in-place (or focuses an existing singleton tab and closes the Blank Tab). `Blank` declares `is_chat_pane() == false` and `belongs_to_thread() == false`, so agent ask sheets and thread drafts never attach to it.

On Monochrome and ANSI-16 profiles, background fills converge safely onto `theme.element_bg`.

The TabBar also owns its own lifecycle: overflowing titles dissolve toward the pill's background color over `TAB_TITLE_FADE_WIDTH` columns instead of appending `…`, a hovered pill replaces its trailing title columns in place with a `✕` (no resting reserve, no reflow), the strip ends with a `+` whose three columns are budgeted **before** any title, and a pill whose title overflowed at rest reveals it through one bounded, one-way slide while the pointer rests on it. See §2.1.

The TabBar spans the terminal width. Tab activity uses the title itself. Running tabs shimmer and other states use semantic text colors. An empty strip retains the new-tab action.

### 2.1 TabBar Lifecycle Affordances

The row is not only a list of workspaces; it is also where they are created and
closed.

| Affordance | Where | When it is painted | Hit target |
| :--- | :--- | :--- | :--- |
| Close (`✕`, `x` on ASCII) | Inside the pill, one column in from its trailing edge | Only while the pointer is on the pill | Mounted only in the frame that painted it, and only for the pill it belongs to |
| Add (`+`, `[+]` on framed surfaces) | Immediately after the last overflow marker | Always, whenever the row has room for its three reserved columns | Mounted only when it was painted |
| Title reveal | The hovered pill's title window | Only while the pointer is on a pill whose title overflows | — (pointer-only; the keyboard path is `Alt-w` / `Alt-t`) |

Resting pills do **not** reserve blank columns for the close mark — every
interior column goes to the title. On hover, the close mark replaces the
rightmost `TAB_CLOSE_WIDTH` (2) columns of the title slot in place (separator +
glyph), so the pill's rect and the strip's total width stay byte-identical and
the row never reflows under the pointer. Overflowing titles fade smoothly toward
the pill background over `TAB_TITLE_FADE_WIDTH` (4) edge columns instead of
appending `…` (degrading to `Modifier::DIM` on non-chromatic surfaces). A pill's
floor is `TAB_PILL_MIN_WIDTH = 8`, which guarantees the close slot always fits
beside legible title characters.

The reveal is **one-way and bounded**: it rests (`TAB_TITLE_MARQUEE_CADENCE.hold_ms`),
slides toward the tail, and stays there. A focused table row ping-pongs because
the reader is inspecting a value; a hovered tab title is read once, so snapping
back would take away the text the reader waited for. While the pass is in flight
the draw reports `reveal_active`, and the event loop keeps its animation
heartbeat only for that long — an idle strip costs no frames.

Close is addressed by the pill the pointer names, never by the active tab: the
pointer names a workspace, and a close that resolved to a different one would
close a tab the user never pointed at.

On `SceneKind::Thread`, the single-row SceneBar reads **who → how → what → where** left to right ( `[INV-HEAD-09]`, `[INV-HEAD-10]`; revised by `[INV-HEAD-11]`, `[INV-HEAD-12]`). On chromatic surfaces, the staffed role renders as a bare uppercase bold brand token (`DEVELOPER`); on non-chromatic framed surfaces, it falls back to intact brackets (`[DEVELOPER]`). Pinning the role and safety posture at the left edge keeps their screen coordinates constant across the title lifecycle: while untitled, the title slot stays completely silent (giving full horizontal slack to the workspace path) and when an authentic title arrives, it appears in place without shifting any sibling element. Anchoring the workspace to the right edge keeps it stationary when toggling `/auto-approve` in relaxed widths.

Posture is a **closed vocabulary of lowercase tokens**, not sentences, and only deviations from the safe default are drawn (interactive confirmation + workspace-confined file tools). `auto` means tool calls are approved without asking (`--auto-approve` / `/auto-approve on`); `open` means file tools may leave the workspace (`/confinement off`). Lowercase keeps the token from competing with the uppercase role token (`DEVELOPER`), and the bare (unbracketed) form keeps it from reading as a `[2 queued]`-style count. Each token is deliberately self-describing (`auto`, `open` name the state they assert), so the bar needs no tooltip layer; the authoritative long-form wording lives in the slash-command catalog (`BuiltinCmd::SPECS` in `nuo-server`), projected by `/auto-approve on|off` and `/confinement on|off`. Permanent chrome carries tokens only (`[INV-TUI-12]`: no decorative emoji, terse professional tokens), and peer elements separate by `JOIN_ENUMERATE_COLS` pure whitespace without punctuation glyphs.

Path shortening uses the shared `PathView` ladder (`Full` → `.../parent/leaf` → fish → basename → middle-truncate), so the **leaf** survives and ancestors are elided — the opposite of tail truncation. `SCENE_BAR_WORKSPACE_MIN_COLS` (4) is the ladder's own last stop — the bare leaf, which still names the project — so the floor is set where honest information actually runs out rather than above it. Below that the path is dropped: the bar either names the workspace or stays silent about it.

Priority on the Thread SceneBar is **posture (whole tokens only) > role > fair-share title/workspace with slack redistribution** (`[INV-HEAD-10]`, `[INV-HEAD-11]`). The posture block is budgeted first and individual tokens are never truncated — a clipped `open` reading `op` would still be painted in the warning tone, asserting a safety state the session may not hold. The role token takes pressure next: on chromatic surfaces it elides bare (`SECURITY-AUDI…`) down to a 4-column floor (`DEV…`); on framed surfaces it elides inside intact brackets (`[SECURITY-AU…]`) down to a 5-column floor (`[DEV…]`); below the floor it disappears rather than degrading to a single-letter fragment. Remaining columns split fairly between authentic title and workspace with slack flowing to whichever side needs it (when untitled, 100% of remaining columns flow directly to workspace). Below the combined floor (`SCENE_BAR_WORKSPACE_MIN_COLS + SCENE_BAR_IDENTITY_MIN_COLS`), the row prefers workspace over title because `TabBar` already names the active thread tab.

Every truncation marker comes from `theme.glyphs.ellipsis` (`…` under Unicode, `...` under ASCII), so a non-Unicode terminal degrades with the rest of the chrome.

---

## 3. Footer Stack

The footer is a **declarative** stack: the caller lists rows `(id, height)` in draw order and a single `place` pass computes each rect and the total height (`crates/nuo-view/src/footer_stack.rs`). The row identity enum is exhaustive:

| `FooterRowId` | Height | Purpose |
| :--- | :--- | :--- |
| `TopGap` | `FOOTER_TOP_GAP_ROWS = 0` | Persistent separator between transcript and chrome |
| `ActivityStrip` | `ACTIVITY_STRIP_ROWS = 1` (or 0) | Consolidated status: queued follow-ups, background tasks, active round |
| `Composer` | adaptive, `COMPOSER_MIN_HEIGHT = 4` | The input box |
| `ModelBar` | `MODEL_BAR_ROWS = 1` (or 0) | Context usage meter + model identity (the route's catalog-resolved label, name-first / id-fallback — never the raw `vendor/model` wire id) |

The rows place flush by construction: the zero-gap tokens (`FOOTER_TOP_GAP_ROWS`, `ACTIVITY_COMPOSER_GAP_ROWS`, `COMPOSER_HINT_GAP_ROWS`, all `0`) mean no gap row is ever inserted between adjacent chrome rows. This flush-ness is the contract asserted by `crates/nuo-view/src/footer_stack.rs`.

### 3.1 History Search Borrows the Composer Slot

`Ctrl+R` opens the history search as two cooperating halves with one owner each:

- **List panel** (floating above the composer, never taller than 10 rows + 4 chrome rows: top pad, header, query row, bottom pad). The header names the surface and the match count; the query row is the live fuzzy filter with its own caret (`CaretOwner::Overlay`); the body lists the ranked rows, collapsing multi-line entries to one line with a quantified `↵ N lines` cue. `↑`/`↓` (and `Ctrl+P`/`Ctrl+N`, `Ctrl+R`/`Ctrl+Shift+R`) walk the selection; the wheel over the panel scrolls the list. The panel's ceiling is the lower of the activity bar's top edge and the head band's bottom edge, so it never paints over live chrome.
- **Preview** (the `FooterRowId::Composer` slot, painted read-only). It shows the selected entry's full text soft-wrapped to the slot width with fuzzy-match highlights, re-anchoring to the first fuzzy match (or the top) whenever the selection or query changes. Its height is a fixed budget for the whole search session — `clamp(chat_viewport_height / 3, 4, chat_viewport_height / 2)` — so browsing candidates never resizes the footer or shifts the list above it. `PgUp`/`PgDn` (and `Ctrl+↑`/`Ctrl+↓`, `Ctrl+Home`/`Ctrl+End`) page the preview; the wheel over the preview scrolls it. Overflow is disclosed only when present: the padding rows turn into `↑ N lines  PgUp` / `↓ N lines  PgDn`, and the meta row appends an `a–b/N lines` readout.

The composer draft is never touched, stashed, or borrowed (`[INV-INPUT-01]`): returning from the search finds it intact, and the preview's badge names the role and whether unsent draft text survived the slot swap.

---

## 4. Design Tokens

Sizes come from `crates/nuo-ui-primitives/src/design.rs` (non-color tokens). Values below are the source of truth.

### Row counts and heights

| Token | Value | Meaning |
| :--- | :--- | :--- |
| `PAGE_HEADER_ROWS` | 2 | Uniform head-band rows across all scenes (TabBar + SceneBar) |
| `ACTIVITY_STRIP_ROWS` | 1 | Consolidated activity strip height |
| `MODEL_BAR_ROWS` | 1 | Model/hint bar height |
| `QUEUE_BAR_ROWS` | 1 | Queue bar height (retained token) |
| `COMPOSER_VERTICAL_CHROME_ROWS` | 3 | Composer chrome around the text (pad + gap + meta row) |
| `COMPOSER_MIN_HEIGHT` | 4 | Minimum composer height for a one-line draft |
| `COMPOSER_MAX_HEIGHT_DIVISOR` | 2 | Composer grows to at most `terminal_height / 2` |
| `SCENE_BAR_WORKSPACE_MIN_COLS` | 4 | Honesty floor for the Thread SceneBar's workspace path — the ladder's last stop (bare leaf). Below it the path is dropped rather than drawn as a fragment |
| `SCENE_BAR_IDENTITY_MIN_COLS` | 6 | Minimum columns for the identity/title slot when sharing the Thread SceneBar with a workspace path |

### Gap rows (flush-ness contract)

| Token | Value | Meaning |
| :--- | :--- | :--- |
| `FOOTER_TOP_GAP_ROWS` | 0 | Transcript ↔ footer breathing (content owns its own scroll padding) |
| `ACTIVITY_COMPOSER_GAP_ROWS` | 0 | ActivityStrip ↔ Composer |
| `COMPOSER_HINT_GAP_ROWS` | 0 | Composer ↔ hint bar |
| `STREAM_TOP_GAP_ROWS` | 1 | Scroll padding at the top of the message stream |
| `STREAM_BOTTOM_GAP_ROWS` | 1 | Scroll padding at the bottom of the message stream |
| `MESSAGE_GAP_ROWS` | 1 | Between transcript messages |

### Insets and gutters

| Token | Value | Meaning |
| :--- | :--- | :--- |
| `TRANSCRIPT_H_INSET` | 2 | Uniform horizontal inset applied once at the transcript band entry point; also the SceneBar frame gutter |
| `TABBAR_H_INSET` | `= TRANSCRIPT_H_INSET` (2) | Horizontal inset of the top `TabBar` tier content — aligns Tier 1 vertically with Tier 2 (`SceneBar`) and the transcript stream while `tabbar_bg` bleeds full width; tabs butt seamlessly with alternating backgrounds |
| `TAB_CLOSE_WIDTH` | 2 | Columns a hovered pill replaces at the trailing end of its title slot for the close mark (separator + glyph), without reserving space at rest or reflowing the strip |
| `TAB_TITLE_FADE_WIDTH` | 4 | Edge columns over which an overflowing tab title fades toward the pill background instead of appending `…` |
| `TAB_ADD_WIDTH` | 3 | Columns reserved for the trailing add-tab affordance (`" + "` / `"[+]"`), budgeted before any title |
| `TAB_PILL_MIN_WIDTH` | 8 | Narrowest pill; guarantees the in-place hover close mark always fits beside legible title characters |
| `TRANSCRIPT_BODY_LEADING_INDENT` | 2 | Only indent prose adds atop the already-inset band |
| `FOOTER_H_INSET` | `= TRANSCRIPT_H_INSET` | Same inset inside the footer band |
| `MODEL_BAR_INNER_PADDING` | 1 | Edge indent of the model-bar cluster |
| `MODEL_BAR_GAP_MIN` | 2 | Minimum gap between the model bar's two halves |

### Minimum terminal geometry

| Token | Value | Meaning |
| :--- | :--- | :--- |
| `MIN_TERMINAL_COLS` | 44 | Narrowest usable width (fits the 42-column wordmark with margin) |
| `MIN_TERMINAL_ROWS` | 12 | Shortest usable height (head + footer chrome + a transcript row) |

Below either minimum, `design::below_minimum(width, height)` is the single authority: the renderer swaps the whole UI for a centered "terminal too small" notice (`draw_too_small_notice`), and the event loop freezes input and animation so nothing changes behind the notice.

---

## 5. Viewport Margins

The content body's margins are defined in `crates/nuo-ui-primitives/src/primitives.rs`, not `design.rs`:

| Token | Value | Meaning |
| :--- | :--- | :--- |
| `VIEWPORT_TOP_MARGIN` | 1 | Top margin used by `viewport_rect` for floating surfaces (modals, completion menus). Full-screen scenes are composed on `scene_frame` and do not use it |
| `VIEWPORT_BOTTOM_MARGIN` | 1 | Global client bar below the scene footer |
| `VIEWPORT_H_MARGIN` | 0 | Content-body horizontal margin |

`render::transcript_band_rect` (`src/shell/render/mod.rs`) is the single point where `TRANSCRIPT_H_INSET` is applied, so no downstream component re-clips or hand-pads a leading gutter.

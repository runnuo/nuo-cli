---
id: ADR-0005
title: "Notice Center: Client-Global Inbox, Origin Attribution, Release Valves, and Durable Journal"
status: accepted
date: 2026-12-22
scope: [nuo-cli]
---

# 0005. Notice Center: Client-Global Inbox, Origin Attribution, Release Valves, and Durable Journal

The notice center (`DialogKind::Notices`) is the single client-global surface
where operational disclosures land across threads, workspaces, and the client
process itself. Prior to this decision it suffered from four compounding flaws:

1. **Foreign visual chrome**: a vertical `▌` bar down the left edge of every
   selected multi-line card — an idiom used nowhere else in the modal design
   system — paired with a hardcoded 24-row panel height and wrapped headlines
   that duplicated themselves when expanded.
2. **Missing origin attribution**: thread- and workspace-scoped disclosures
   dropped their `session_id` at the translator boundary, making multi-tab
   notices indistinguishable.
3. **No release valves**: `d` and `x` both wiped the entire log, transient retry
   sequences stacked one row per attempt, and recovered faults remained active
   forever.
4. **No durable history**: the in-memory `SurfaceLog` died with the process and
   `clear` destroyed the only structured record, leaving no clean way to inspect
   past failures after dismissing them.

## Decisions

### 1. Decouple the Working Inbox from the Durable Journal

- **Working Inbox (`SurfaceLog(SurfaceId::NOTICES)`)**: remains an in-memory,
  bounded (`CAPACITY = 128`), client-global (`DialogScope::App`) collection of
  active and recent disclosures. It is optimised for fast scanning and low
  anxiety: users can dismiss individual items (`d`) or clear the inbox (`x`)
  freely.
- **Durable Journal (`notices.jsonl`)**: every retained notice is appended as a
  single structured JSON line (`ts_ms`, `severity`, `topic`, `origin`, `title`,
  `detail`) in the client's XDG state log directory alongside `client.log`, with
  bounded size rotation (`2 MiB`, one backup `notices.jsonl.1`). Write failures
  fail soft and never disrupt the TUI. Dismissing or clearing the inbox never
  mutates the journal. Pressing `h` inside the Notice Center toggles a
  read-only `history` view loaded on demand from `notices.jsonl` (and its `.1`
  rotated predecessor), so past faults remain inspectable even after `x` clear
  or CLI restart.

### 2. Stay Client-Global, Carry Explicit Origin Attribution

Notices remain `DialogScope::App` so background-tab faults are never silently
swallowed. Every notice carries an optional [`NoticeOrigin`] (`thread_id` +
human-readable `label` resolved from the tab title, host session title, or short
thread id):

- **App-global notices** (`link`, `oauth`, `models`, `copy`, `client`) carry
  `origin = None`.
- **Thread/workspace-scoped notices** (`retry`, `images`, `command`, `trust`,
  `attach`, routed `AgentNotice`) preserve their `thread_id` through the
  translator and resolve a readable origin label at recording time.

The viewer supports cycling its filter (`Tab` / `f`): `All` → `Faults` →
`This thread` (when viewing a thread), and jumping directly to the originating
open tab with `g`.

### 3. Release Valves and Anti-Accumulation

- **Single-item dismiss (`d` / `Backspace` / `Delete`)**: removes only the
  highlighted notice from the inbox.
- **Clear inbox (`x`)**: empties the inbox without touching the durable journal.
- **Coalescing**: consecutive retry setbacks for the same `thread_id` coalesce
  into the existing active retry entry (updating the latest attempt summary and
  incrementing `count`, shown as a parenthetical secondary measure `(×N)` per
  `visual-language.md`), while every individual attempt is still written to the
  durable journal.
- **Auto-resolve**: when a thread's transport setback clears (round completes or
  subsequent model output arrives) or the server link recovers, matching active
  transient faults are marked `resolved = true` — dimmed in the list and
  excluded from active fault counts.

### 4. Break Clean on Visual Presentation

The notice center adopts the standard two-level modal grammar shared by `Tools`,
`Connections`, and `Models`:

- **No left `▌` guide bar.** Selection uses the canonical full-row background
  highlight (`row_style`), with `Modifier::REVERSE` on non-chromatic profiles.
- **Newest first.** Index `0` is the newest notice, so opening the modal lands
  at the top of the list without scrolling.
- **Level 1 (Compact Single-Row List)**: one line per notice with fixed-width
  aligned columns (`severity_band` topic pill, optional muted origin column,
  `End`-truncated headline with optional `(×N)` count, right-aligned `HH:MM`),
  separated by `JOIN_ENUMERATE_COLS` (2 spaces) and zero middle dots. Panel
  height is content-sized (`desired` rows clamped by `ContentModalSpec::TOOLS`)
  instead of hardcoded to 24 rows.
- **Level 2 (Drill-In Detail View)**: pressing `Enter` opens a dedicated detail
  view with breadcrumb header `Notices › {topic}` (`breadcrumb_parts`), metadata
  line (origin, timestamp, status), unwrapped full title, and optional `detail`
  body rendered via `render_selectable_body` for scrolling and drag-selection.
  Pressing `c` / `y` in Level 2 copies only the focused notice with its full
  `detail` body; in Level 1 it copies the retained diagnostic block including
  the `notices.jsonl` path. `Esc` returns to the list; a second `Esc` closes
  the modal.

## Rejected Alternatives

- **Per-thread-only notice logs**: rejected because a background thread failing
  with a retry loop or workspace trust change must remain visible from any tab.
- **Inline multi-line card expansion**: rejected because multi-line HTTP error
  bodies and command receipts blow up list scroll geometry and previously caused
  duplicated headlines. Two-level drill-in gives full viewport space to
  diagnostics while keeping the list scannable.
- **Persisting the inbox directly**: rejected because conflating "what still
  needs my attention" with "audit log of everything that ever happened" forces
  users to choose between permanent clutter and destroying forensic history.

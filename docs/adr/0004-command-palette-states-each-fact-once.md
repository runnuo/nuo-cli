---
id: ADR-0004
title: "The command palette states each fact once"
status: accepted
date: 2026-02-11
scope: [nuo-cli]
---

# 0004. The command palette states each fact once

The palette is a list of verbs read at speed. Its cost is measured in *decisions
per line*, not in information per line, so every fact it prints occupies one
column and appears once.

1. **The key column holds keys.** A row that cannot run keeps its chord, dimmed
   (`theme.dim()`: the inert-locked tone), and states why once in the line under
   the list. A reason is prose; printed where the chords live it read as a chord
   (`highlight an entry first (Ctrl-p)` beside `Shift-Tab`).
2. **A state token owns a slot.** `caution` / `danger` sit in a fixed-width slot
   beside the key column, so the tokens stack down one column instead of trailing
   each title to wherever it ends.
3. **A narrower group names itself.** When verbs address a narrower object than
   the scene (the chat entry verbs act on the highlighted entry, not the thread),
   the group gets its own heading. The heading carries the precondition for all
   its rows, which is why the rows do not repeat it.
4. **A description adds a fact.** Command descriptions do not echo the title, the
   chord, or the alias the row already paints, and a cause follows an em dash
   rather than a parenthetical. A test holds the registry to this.
5. **Chrome yields to rows.** The rule under the query and the detail line give
   up their rows before the list shows nothing, and a title elides before the
   chord column does.

Rejected: hiding entries that cannot run. The palette is also how a user learns
the chord for a verb they cannot run yet; a row with a reason is a question
waiting to be asked (`[INV-PAL-CTX-04]`), and pressing <kbd>Enter</kbd> on it
answers. The row stays, the prose leaves.

Rejected: a second legend in the footer. The sigil legend is taught in the empty
query field, where the typing happens; the footer keeps only what the modal
itself does (`↑↓` move, `Enter` run, `Esc` close).

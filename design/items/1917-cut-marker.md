One cut mark per view, none of them a bare `...` (#1917, #1924 item 4; no schema change; 2026-12-02).
A cut (truncated) text must never be mistakable for an uncut one. `pre_edit::shown` and the read/wait handoff payload ended a cut with `...`, but a real path may end in dots (the plain alphabet is letters, digits and `. _ / -`), and a handoff payload may too, so `a...` could be a cut or the whole text. Owner decision, 2026-12-02: the mark is `[cut]` in both places.

The marker table (what each view appends to a cut text, and why it is unambiguous):

| View | Mark | Why it cannot be an uncut text |
|---|---|---|
| `pre_edit::shown` and `clip` (hook digest, board asks, offers and members, toolguard, pr_lifecycle, machine_checkpoint, the pre-edit warning) | `[cut]` (`pre_edit::CUT`) | the plain alphabet has no bracket; every other character is shown as `?`, so a shown text never spells `[cut]` by itself |
| `handoff_suffix` (the payload in `read` and `wait`) | `[cut]` | the line keeps literal backslashes, so a backslash mark would be ambiguous; see the limit below |
| `safe_clip` (escaped text) | `\...` (unchanged) | an escaped body holds no bare backslash, so `\...` is not text |
| the summary cut | `\..` (unchanged) | same reason |

Not changed, out of the decision's scope and still ending a cut in `...`: `briefing::headline` (a free-text headline whose brackets are already turned into parentheses) and the task title clip in `domain/tasks.rs`. They are free text, not a path or payload shown as data for a command, and the ambiguity there was not part of #1917; a follow-up can move them to `[cut]` if the owner wants every view to match.

A shown text that is cut also reports `same=false`, so no command is ever built from it; that part is unchanged. The test `the_cut_mark_cannot_come_from_a_path_because_brackets_are_not_plain` pins that no bracket is plain.

Limit, honestly: a handoff payload is free text and keeps its brackets, so a payload that itself ends in the characters `[cut]` reads like a cut one. The payload is data from another member, shown inside `[handoff KIND payload=...]`; the mark removes the common ambiguity (a payload that ends in dots) and not a deliberate lookalike. The clients (Python, TypeScript) never read or parse any cut mark: they receive the full payload over the wire, and the cut is only a display of `read` and `wait` output.

Tests: `a_cut_text_is_marked_cut_and_an_uncut_path_ending_in_dots_is_not` and the bracket test in `domain/pre_edit.rs`, and `a_cut_handoff_payload_is_marked_cut_and_an_uncut_one_ending_in_dots_is_not` in `tests/handoff.rs`.

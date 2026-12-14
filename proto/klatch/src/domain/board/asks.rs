//! The `asks:` section of the board text.

use super::{ASKER_GONE_AFTER_SECS, BOARD_LIST_LIMIT, Board, Now, age_hm, more, section};
use crate::domain::flat;
use crate::domain::hook::clip;

/// The `asks:` section.
pub(super) fn render(board: &Board, now: Now, out: &mut String) {
    let shown: Vec<_> = board
        .asks
        .iter()
        .filter(|a| !board.ask_expired(a, now.0))
        .collect();
    let none = shown.is_empty().then_some("no open asks");
    section(out, "asks:", none);
    for a in shown.iter().take(BOARD_LIST_LIMIT) {
        let mut summary = a.summary(now.0);
        if board.asker_gone(a) && now.since(a.ts) > ASKER_GONE_AFTER_SECS {
            summary = match summary.strip_suffix(']') {
                Some(open) => format!("{open}, asker gone]"),
                None => "[asker gone]".into(),
            };
        }
        let gap = if summary.is_empty() { "" } else { " " };
        let state = if a.claimed { "claimed" } else { "unclaimed" };
        out.push_str(&format!(
            "  #{} {} {state} {}{gap}{summary}: {}\n",
            a.seq,
            flat(&a.sender),
            age_hm(now.since(a.ts)),
            clip(&a.text)
        ));
        // what the ask points at (#1318): inert text, one line each, snippets only by size
        for line in crate::domain::ref_lines(&a.refs, false) {
            out.push_str("  ");
            out.push_str(&line);
            out.push('\n');
        }
    }
    more(out, shown.len(), "asks");
}

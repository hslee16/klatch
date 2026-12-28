//! The `waiting on your user` section of the board text: `decision:` asks the user has not answered in a
//! prompt and no claimer has answered (#3253). Absent when there are none.

use super::{BOARD_LIST_LIMIT, Board, Now, age_hm, more, section};
use crate::domain::flat;
use crate::domain::hook::clip;

/// The `waiting on your user` section.
pub(super) fn render(board: &Board, now: Now, out: &mut String) {
    // left out as an open ask is (#2846): old, its asker gone and nobody on it
    let gone = |a: &crate::domain::Message| {
        board.ended.contains(&a.sender)
            && !board.asks.iter().any(|o| o.seq == a.seq && o.claimed)
            && board.old_for_the_board(a.ts, now.0)
    };
    let shown: Vec<_> = board.waiting_on_user.iter().filter(|a| !gone(a)).collect();
    if shown.is_empty() {
        return;
    }
    section(out, "waiting on your user (reply `D<N>: words`):", None);
    for a in shown.iter().take(BOARD_LIST_LIMIT) {
        out.push_str(&format!(
            "  #{} {} {}: {}\n",
            a.seq,
            flat(&a.sender),
            age_hm(now.since(a.ts)),
            clip(&a.body)
        ));
    }
    more(out, shown.len(), "decisions");
}

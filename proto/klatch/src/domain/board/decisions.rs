//! The `waiting on your user` section of the board text: open `decision:` asks the user has not answered in a
//! prompt (#3253). Absent when there are none.

use super::{BOARD_LIST_LIMIT, Board, Now, age_hm, more, section};
use crate::domain::flat;
use crate::domain::hook::clip;

/// The `waiting on your user` section.
pub(super) fn render(board: &Board, now: Now, out: &mut String) {
    let shown: Vec<_> = board
        .asks
        .iter()
        .filter(|a| board.waiting_on_user.contains(&a.seq) && !board.ask_expired(a, now.0))
        .collect();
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
            clip(&a.text)
        ));
    }
    more(out, shown.len(), "decisions");
}

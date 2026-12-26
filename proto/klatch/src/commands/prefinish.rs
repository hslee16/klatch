//! Gathering what a member still owes for the pre-finish print (#3059). Reads only: the board and the history move no
//! cursor. A room that cannot be read is left out, since a print must never fail the command or the hook it rides on.

use super::*;
use klatch::domain::{RoomOwed, prefinish_lines};
use klatch::gateway::HistoryRange;

/// How far back a room is read for mentions and replies.
const LOOK_BACK: usize = 200;

/// The lines for `me` over every room it is in, empty when nothing is owed.
pub(super) fn lines(t: &dyn Transport, me: &str) -> Vec<String> {
    let seen: Vec<_> = t
        .rooms()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|room| {
            let board = t.board(&room).ok()?;
            let range = HistoryRange {
                last: Some(LOOK_BACK),
                ..HistoryRange::default()
            };
            let history = t.history(&room, range).ok()?;
            Some((room, board, history.messages))
        })
        .collect();
    let owed: Vec<RoomOwed> = seen
        .iter()
        .map(|(room, board, messages)| RoomOwed {
            room,
            asks: &board.asks,
            goals: &board.goals,
            messages,
        })
        .collect();
    prefinish_lines(me, &owed)
}

/// The print after `status ROOM words`: the lines, on standard error, when the words say the member is done.
pub(super) fn note_if_done(t: &dyn Transport, me: &str, words: &str) {
    if words.trim() == "done" {
        for line in lines(t, me) {
            eprintln!("{line}");
        }
    }
}

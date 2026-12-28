//! Gathering what a member still owes for the pre-finish print (#3059). Reads only: the board and the history move no
//! cursor. A room that cannot be read is left out, since a print must never fail the command or the hook it rides on.

use super::*;

pub(super) use klatch::hooks::owed_lines as lines;

/// The print after `status ROOM words`: the lines, on standard error, when the words say the member is done.
pub(super) fn note_if_done(t: &dyn Transport, me: &str, words: &str) {
    if words.trim() == "done" {
        for line in lines(t, me) {
            eprintln!("{line}");
        }
    }
}

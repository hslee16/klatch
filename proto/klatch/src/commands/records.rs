//! The commands that are a post with a fixed word in front: `fact` (#3057), `goal`, `part` and `part-done` (#3054).
//! One place builds the room and the text, for the local path and for the daemon path alike.

use crate::args::MessagingCmd;
use anyhow::Result;

/// The room and the text such a command posts, or `None` when `cmd` is another command.
pub(crate) fn record_post(cmd: &MessagingCmd) -> Option<Result<(String, String)>> {
    let (room, body) = match cmd {
        MessagingCmd::Fact { room, how, what } => {
            (room, klatch::domain::fact_body(&what.join(" "), how))
        }
        MessagingCmd::Goal { room, text } => (room, klatch::domain::goal_body(&text.join(" "))),
        MessagingCmd::Part {
            room,
            goal,
            after,
            text,
        } => (
            room,
            klatch::domain::part_body(*goal, *after, &text.join(" ")),
        ),
        MessagingCmd::PartDone { room, part } => (room, Ok(klatch::domain::part_done_body(*part))),
        _ => return None,
    };
    Some(
        body.map(|b| (room.clone(), b))
            .map_err(|e| anyhow::anyhow!(e)),
    )
}

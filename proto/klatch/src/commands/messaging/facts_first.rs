//! `klatch facts-first ROOM on|off` (#3057): the creator of a room has session starts brief it facts first.

use super::*;

pub(super) fn run(t: &dyn Transport, room: &str, state: &str) -> Result<()> {
    let on = state == "on";
    t.set_room_facts_first(room, on)?;
    let now = if on { "facts first" } else { "the usual way" };
    println!("{room} is now briefed {now} (audited)");
    Ok(())
}

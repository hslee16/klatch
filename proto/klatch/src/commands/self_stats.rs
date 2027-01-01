//! `klatch stats --me` (#3066): the member's own numbers, from the board, claims and messages it can already read; and
//! `klatch stats ROOM` (#3058): the counts of a room the member has joined.

use super::*;

pub(super) fn run(ctx: &Ctx, room: Option<String>, me: bool, json: bool) -> Result<()> {
    if !me {
        // the room view (#3058): one room, counts only, for a member of it
        let Some(room) = room else {
            bail!(
                "klatch stats ROOM shows the counts of a room you have joined; klatch stats --me shows your own"
            );
        };
        let stats = ctx.t.room_stats(&room)?;
        if json {
            println!("{}", stats.to_json());
        } else {
            print!("{}", stats.to_text());
        }
        return Ok(());
    }
    let report = ctx.t.self_stats(room.as_deref())?;
    if json {
        println!("{}", report.to_json());
    } else {
        print!("{}", report.to_text());
    }
    Ok(())
}

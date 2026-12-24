//! `klatch stats --me` (#3066): the member's own numbers, from the board and the claims it can already read; and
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
    let rooms = match room {
        Some(room) => vec![room],
        None => ctx.t.rooms()?,
    };
    // a room whose reads are refused is left out, as `summary` leaves it out
    let read: Vec<klatch::domain::SelfRoom> = rooms
        .iter()
        .filter_map(|r| {
            let board = ctx.t.board(r).ok()?;
            let claims = ctx.t.claims(r).ok()?;
            Some(klatch::domain::self_room(ctx.me, ctx.now, &board, &claims))
        })
        .collect();
    if json {
        println!("{}", klatch::domain::render_self_json(ctx.me, &read));
    } else {
        print!("{}", klatch::domain::render_self(&read));
    }
    Ok(())
}

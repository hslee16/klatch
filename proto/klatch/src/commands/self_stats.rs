//! `klatch stats --me` (#3066): the member's own numbers, from the board and the claims it can already read.

use super::*;

pub(super) fn run(ctx: &Ctx, room: Option<String>, me: bool, json: bool) -> Result<()> {
    if !me {
        bail!(
            "klatch stats shows your own numbers: run `klatch stats --me` (the room view is a separate ticket, #3058)"
        );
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

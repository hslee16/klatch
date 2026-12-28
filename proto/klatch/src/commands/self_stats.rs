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
            let mut own = klatch::domain::self_room(ctx.me, ctx.now, &board, &claims);
            own.posts = ctx.t.room_stats(r).ok().and_then(|s| {
                klatch::domain::own_posts(ctx.me, &s.senders_top, klatch::domain::ROOM_STATS_TOP)
            });
            own.state = ctx
                .t
                .who(r)
                .ok()
                .and_then(|ms| ms.into_iter().find(|m| m.name == ctx.me))
                .and_then(|m| klatch::domain::state_word(m.status.as_deref()?));
            let range = klatch::gateway::HistoryRange {
                last: Some(klatch::domain::SELF_LOOK_BACK),
                ..Default::default()
            };
            own.recent = ctx
                .t
                .history(r, range)
                .ok()
                .map(|h| klatch::domain::recent(ctx.me, ctx.now, &h.messages));
            Some(own)
        })
        .collect();
    // counted since the latest session start, which is what the hooks' budget counts (#1406)
    let runs = ctx.t.hook_runs(ctx.me).ok();
    let hook_bytes = runs.as_ref().map(|runs| {
        let used: i64 = runs.iter().map(|r| r.since_start).sum();
        used.max(0) as u64
    });
    let time = runs
        .as_deref()
        .and_then(klatch::domain::ActivityTime::from_runs);
    if json {
        println!(
            "{}",
            klatch::domain::render_self_json(ctx.me, &read, hook_bytes, time)
        );
    } else {
        print!("{}", klatch::domain::render_self(&read, hook_bytes, time));
    }
    Ok(())
}

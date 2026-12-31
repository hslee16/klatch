//! The note that the addressee of a post or dm is not running (#2841), on standard error at post time.

use super::*;

/// The note (#2841) that the addressee of a dm is not running, on standard error: it said done or has no live
/// session. At most once per five minutes per sender per addressee: an earlier dm of the sender in the room within
/// that time already drew it. A member found in no room the caller can see says nothing. Returns the record of a
/// member that is running, so that `state_note` speaks from the same read and cannot contradict this one (#3474).
pub(super) fn dm_note(
    ctx: &Ctx,
    member: &str,
    room: &str,
    seq: i64,
) -> Option<klatch::domain::MemberInfo> {
    let t = ctx.t;
    let all = visible_members(t);
    let m = latest_record(&all, member)?;
    let Some(note) = klatch::domain::gone_note(&m, &all, ctx.now) else {
        return Some(m);
    };
    if !told_recently(t, room, (ctx.me, ctx.now), |msg| msg.seq != seq) {
        eprintln!("{note}");
    }
    None
}

/// What klatch saw of the addressee of a private ask that is still running (#3252); a gone one is `dm_note`'s.
pub(super) fn state_note(running: Option<klatch::domain::MemberInfo>, now: i64) {
    if let Some(state) = running.and_then(|m| klatch::domain::addressee_state(&m, now)) {
        eprintln!("{state}");
    }
}

/// The notes on the `@name`s of a post (#2777), on standard error: a name that is no member, and a member not seen for
/// a while. Only read when the text has an `@`; a failure to read the members says nothing.
pub(super) fn address_notes(t: &dyn Transport, room: &str, (me, now): (&str, i64), body: &str) {
    if !body.contains('@') {
        return;
    }
    if let Ok(members) = t.who(room) {
        for note in klatch::domain::mention_notes(body, me, &members, now) {
            eprintln!("{note}");
        }
    }
}

/// The members of every room the caller can see.
fn visible_members(t: &dyn Transport) -> Vec<klatch::domain::MemberInfo> {
    let Ok(rooms) = t.rooms() else {
        return Vec::new();
    };
    rooms
        .iter()
        .filter_map(|room| t.who(room).ok())
        .flatten()
        .collect()
}

/// The record of `member` with the latest `last_seen` among `all`.
fn latest_record(
    all: &[klatch::domain::MemberInfo],
    member: &str,
) -> Option<klatch::domain::MemberInfo> {
    all.iter()
        .filter(|m| m.name == member)
        .max_by_key(|m| m.last_seen)
        .cloned()
}

/// Whether the caller posted a message in `room` within the quiet window that `counts` (the one just posted does not).
fn told_recently(
    t: &dyn Transport,
    room: &str,
    (me, now): (&str, i64),
    counts: impl Fn(&klatch::domain::Message) -> bool,
) -> bool {
    let range = klatch::gateway::HistoryRange {
        since: None,
        last: Some(20),
    };
    t.history(room, range).is_ok_and(|h| {
        h.messages.iter().any(|m| {
            m.sender == me
                && klatch::domain::secs_between(now, m.ts) < klatch::domain::GONE_QUIET_SECS
                && counts(m)
        })
    })
}

/// The notes (#2841) for `@name`s of a post that are not running (done, or no live session), once per five minutes per
/// sender per addressee: an earlier post of the sender in the room naming the same member within that time already
/// drew it.
pub(super) fn mention_notes(
    t: &dyn Transport,
    room: &str,
    (me, now): (&str, i64),
    body: &str,
    seq: i64,
) {
    if !body.contains('@') {
        return;
    }
    let Ok(members) = t.who(room) else { return };
    for (name, note) in klatch::domain::gone_mentions(body, me, &members, now) {
        let named =
            |m: &klatch::domain::Message| m.seq != seq && klatch::domain::mentions(&m.body, &name);
        if !told_recently(t, room, (me, now), named) {
            eprintln!("{note}");
        }
    }
}

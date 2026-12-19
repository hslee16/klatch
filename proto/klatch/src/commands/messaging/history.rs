//! `klatch history` (#3097 moved it out of messaging.rs, which hit the line cap of its family).

use super::*;

/// `klatch history`: look back without moving a cursor (#518). The output is whole messages up to
/// `HISTORY_MAX_BYTES` (the first is always shown); what is left is counted and the line says where to resume.
/// `klatch history`: one room, or with none every joined room. A `--since` seq belongs to one room, so it needs one.
pub(in crate::commands) fn history_of(
    t: &dyn Transport,
    room: Option<String>,
    (since, last): (Option<i64>, Option<usize>),
    json: bool,
) -> Result<()> {
    if room.is_none() && since.is_some() {
        bail!("--since is a seq in one room: name the room, `klatch history ROOM --since N`");
    }
    for_rooms(t, room, |room| history(t, room, since, last, json))
}

fn history(
    t: &dyn Transport,
    room: &str,
    since: Option<i64>,
    last: Option<usize>,
    json: bool,
) -> Result<()> {
    let found = t.history(room, klatch::gateway::HistoryRange { since, last })?;
    if found.messages.is_empty() {
        if !json {
            eprintln!("klatch: no messages in that range.");
        }
        return Ok(());
    }
    if !json {
        eprintln!("{DATA_RULE}");
    }
    let mut used = 0;
    let mut shown = 0;
    for m in &found.messages {
        let row = if json { m.json_row() } else { message_row(m) };
        if shown > 0 && used + row.len() + 1 > klatch::domain::budget::HISTORY_MAX_BYTES {
            break;
        }
        used += row.len() + 1;
        shown += 1;
        println!("{row}");
    }
    let left = found.messages.len() - shown + found.more;
    if left > 0 {
        let resume = found.messages[shown - 1].seq;
        if json {
            println!("{{\"more\":{left},\"resume_since\":{resume}}}");
        } else {
            println!(
                "[{left} more messages not shown; run `klatch history {room} --since {resume}`]"
            );
        }
    }
    Ok(())
}

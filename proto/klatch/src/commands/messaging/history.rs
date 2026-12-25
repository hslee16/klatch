//! `klatch history` (#3097 moved it out of messaging.rs, which hit the line cap of its family).

use super::*;

/// `klatch history`: look back without moving a cursor (#518). The output is whole messages up to
/// `HISTORY_MAX_BYTES` (the first is always shown); what is left is counted and the line says where to resume.
/// `klatch history`: one room, or with none every joined room. A `--since` seq belongs to one room, so it needs one.
pub(in crate::commands) fn history_of(
    t: &dyn Transport,
    room: Option<String>,
    (since, last): (Option<i64>, Option<usize>),
    (json, decided): (bool, bool),
) -> Result<()> {
    if decided {
        return for_rooms(t, room, |room| decisions(t, room));
    }
    if room.is_none() && since.is_some() {
        bail!("--since is a seq in one room: name the room, `klatch history ROOM --since N`");
    }
    for_rooms(t, room, |room| history(t, room, since, last, json))
}

/// `history ROOM --decisions` (#3253): every message of the kind only the prompt hook writes, over the whole room. A
/// message a member merely worded like one is not among them.
fn decisions(t: &dyn Transport, room: &str) -> Result<()> {
    let mut since = 0;
    let mut found = Vec::new();
    loop {
        let range = klatch::gateway::HistoryRange {
            since: Some(since),
            last: None,
        };
        let page = t.history(room, range)?;
        let Some(last) = page.messages.last().map(|m| m.seq) else {
            break;
        };
        since = last;
        found.extend(
            page.messages
                .into_iter()
                .filter(|m| m.kind.as_deref() == Some(klatch::domain::USER_DECISION_KIND)),
        );
        if page.more == 0 {
            break;
        }
    }
    if found.is_empty() {
        println!("no decisions recorded in {room}.");
        return Ok(());
    }
    eprintln!("{DATA_RULE}");
    for m in &found {
        println!("{}", message_row(m));
    }
    Ok(())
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
    let rows: Vec<String> = found
        .messages
        .iter()
        .map(|m| if json { m.json_row() } else { message_row(m) })
        .collect();
    let budget = klatch::domain::budget::HISTORY_MAX_BYTES;
    // `--last N` (or no range at all) is the NEWEST messages: a cut by the byte budget drops the oldest of them, and
    // says so first (#3186). `--since` alone pages forward from a seq: a cut drops the newest and says where to resume.
    if last.is_some() || since.is_none() {
        let mut used = 0;
        let mut from = rows.len();
        while from > 0 {
            let cost = rows[from - 1].len() + 1;
            if from < rows.len() && used + cost > budget {
                break;
            }
            used += cost;
            from -= 1;
        }
        if from > 0 {
            let resume = found.messages[0].seq - 1;
            if json {
                // after the rows, like the forward form's `more` object
                for row in &rows[from..] {
                    println!("{row}");
                }
                println!("{{\"older\":{from},\"since\":{resume}}}");
                return Ok(());
            }
            println!(
                "[{from} older messages not shown; run `klatch history {room} --since {resume}` to read them oldest first]"
            );
        }
        for row in &rows[from..] {
            println!("{row}");
        }
        return Ok(());
    }
    let mut used = 0;
    let mut shown = 0;
    for row in &rows {
        if shown > 0 && used + row.len() + 1 > budget {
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

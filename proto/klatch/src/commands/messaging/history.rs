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
    for_rooms(t, room, |room| {
        history(t, room, klatch::gateway::HistoryRange { since, last }, json)
    })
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
    range: klatch::gateway::HistoryRange,
    json: bool,
) -> Result<()> {
    // `--last N` (or no range at all) is the NEWEST messages; `--since` alone pages forward from a seq
    let newest = range.last.is_some() || range.since.is_none();
    let found = t.history(room, range)?;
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
    if newest {
        print_newest(room, &rows, found.messages[0].seq - 1, json);
    } else {
        let shown = forward_count(&rows);
        for row in &rows[..shown] {
            println!("{row}");
        }
        let left = rows.len() - shown + found.more;
        print_left(room, left, found.messages[shown - 1].seq, json);
    }
    Ok(())
}

/// Where the newest rows that fit the byte budget start; the last one is always among them.
fn newest_start(rows: &[String]) -> usize {
    let mut used = 0;
    let mut from = rows.len();
    while from > 0 {
        let cost = rows[from - 1].len() + 1;
        if from < rows.len() && used + cost > klatch::domain::budget::HISTORY_MAX_BYTES {
            break;
        }
        used += cost;
        from -= 1;
    }
    from
}

/// How many of the oldest rows fit the byte budget; the first is always among them.
fn forward_count(rows: &[String]) -> usize {
    let mut used = 0;
    let mut shown = 0;
    for row in rows {
        if shown > 0 && used + row.len() + 1 > klatch::domain::budget::HISTORY_MAX_BYTES {
            break;
        }
        used += row.len() + 1;
        shown += 1;
    }
    shown
}

/// A cut by the byte budget drops the oldest of the newest messages, and says so first (#3186); in the JSON form the
/// line comes after the rows, like the forward form's `more` object.
fn print_newest(room: &str, rows: &[String], resume: i64, json: bool) {
    let from = newest_start(rows);
    if from > 0 && !json {
        println!(
            "[{from} older messages not shown; run `klatch history {room} --since {resume}` to read them oldest first]"
        );
    }
    for row in &rows[from..] {
        println!("{row}");
    }
    if from > 0 && json {
        println!("{{\"older\":{from},\"since\":{resume}}}");
    }
}

/// A cut forward page drops the newest and says where to resume.
fn print_left(room: &str, left: usize, resume: i64, json: bool) {
    if left == 0 {
        return;
    }
    if json {
        println!("{{\"more\":{left},\"resume_since\":{resume}}}");
    } else {
        println!("[{left} more messages not shown; run `klatch history {room} --since {resume}`]");
    }
}

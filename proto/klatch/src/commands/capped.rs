//! What `read` and `wait` print for a room, bounded (#1390): whole messages from the oldest unread up to a message count
//! and a byte count, a count of the rest with the command to continue, and only what was shown marked read.

use super::*;

pub(super) fn read(
    t: &dyn Transport,
    (me, now): (&str, i64),
    room: &str,
    peek: bool,
) -> Result<()> {
    use klatch::domain::budget::{READ_MAX_BYTES, READ_MAX_MESSAGES};
    // Always looked at first: what is marked read is only what was shown, and a bounded call shows a part (#1390). The
    // part is the most important one: asks for the reader, direct messages, messages to it, then the rest (#1405).
    let messages: Vec<klatch::domain::Message> =
        t.read_ranked(room)?.into_iter().map(|(_, m)| m).collect();
    if messages.is_empty() {
        eprintln!("{EMPTY_READ_NOTE}");
    } else {
        eprintln!("{DATA_RULE}");
    }
    let shown = print_capped(
        room,
        &messages,
        (false, (READ_MAX_MESSAGES, READ_MAX_BYTES)),
    );
    let omitted = &messages[shown..];
    if !omitted.is_empty() {
        let you = mention_note(omitted, me);
        let next = next_read_command(room, &messages, shown, peek);
        println!(
            "[{} more messages not shown{you}; run `{next}` for the next ones]",
            omitted.len()
        );
    }
    // a peek leaves the messages unread; otherwise only what was shown is marked read, after it was printed. What was
    // shown is not always a prefix of the unread messages (#1405): the cursor moves over the contiguous shown run and
    // the shown seqs beyond it are remembered, so none is shown again and none is lost.
    if !peek && shown > 0 {
        let seqs: Vec<i64> = messages[..shown].iter().map(|m| m.seq).collect();
        t.mark_shown(room, klatch::store::Shown::Read, &seqs)?;
    }
    // a peek leaves the messages unread, so the hook digest still shows them and carries the help itself
    if !peek {
        for line in dm_help_lines(t, me, room, &messages[..shown]) {
            println!("{line}");
        }
        for line in asks_note_lines(t, (me, now), (room, shown > 0), true) {
            println!("{line}");
        }
    }
    Ok(())
}

/// `read --json` (#3097): the unread messages as one JSON object per line, the same cap as the text form, a last
/// `{"more":N}` object when some were left out, and only what was shown marked read. No help or ask lines.
pub(super) fn read_json(t: &dyn Transport, room: &str, peek: bool) -> Result<()> {
    use klatch::domain::budget::{READ_MAX_BYTES, READ_MAX_MESSAGES};
    let messages: Vec<klatch::domain::Message> =
        t.read_ranked(room)?.into_iter().map(|(_, m)| m).collect();
    let rows: Vec<String> = messages.iter().map(|m| m.json_row()).collect();
    let sizes: Vec<usize> = rows.iter().map(String::len).collect();
    let shown = klatch::domain::fit_prefix(&sizes, READ_MAX_MESSAGES, READ_MAX_BYTES);
    for row in &rows[..shown] {
        println!("{row}");
    }
    if shown < rows.len() {
        println!("{{\"more\":{}}}", rows.len() - shown);
    }
    if !peek && shown > 0 {
        let seqs: Vec<i64> = messages[..shown].iter().map(|m| m.seq).collect();
        t.mark_shown(room, klatch::store::Shown::Read, &seqs)?;
    }
    Ok(())
}

/// ", N of them mention you" when any of the messages left out mention the reader, else nothing.
fn mention_note(omitted: &[klatch::domain::Message], me: &str) -> String {
    let for_you = klatch::domain::mentioning(omitted, me);
    if for_you > 0 {
        format!(", {for_you} of them mention you")
    } else {
        String::new()
    }
}

/// The command that shows the messages a bounded `read` left out.
fn next_read_command(
    room: &str,
    messages: &[klatch::domain::Message],
    shown: usize,
    peek: bool,
) -> String {
    if !peek {
        return format!("klatch read {room}");
    }
    // a peek moves nothing, so the same command would show the same messages again. A page in sequence order
    // continues after its last row; a page by importance is not a prefix, so history starts at the oldest unread.
    let since = if klatch::domain::is_reordered(&messages[..shown]) {
        messages.iter().map(|m| m.seq).min().unwrap_or(1) - 1
    } else {
        messages[shown - 1].seq
    };
    format!("klatch history {room} --since {since}")
}

/// One message as `read` and `history` print it: marked, one line, handoff folded in.
pub(super) fn message_row(m: &klatch::domain::Message) -> String {
    row_in(None, m)
}

/// `message_row`, with the room named first when `room` is given (what `wait` prints, as it may watch several).
fn row_in(room: Option<&str>, m: &klatch::domain::Message) -> String {
    let room = room.map_or_else(String::new, |r| format!("{r} "));
    format!(
        "[{room}{} {} {}] {}{}{}{}{}",
        m.seq,
        m.ts,
        m.sender_label(),
        body_flat(&m.body),
        m.reply_mark(),
        m.scope_mark(),
        m.refs_mark(),
        m.handoff_mark()
    )
}

/// Print the first messages of `messages` that fit the cap `(messages, bytes)`, each with its reference lines, and
/// return how many were printed (#1390). A message is never split: it is shown whole or left for the next call. The
/// first is always shown, and when it alone is larger than the byte cap it is cut with a marker that says how many bytes
/// were cut and how to read all of it, so a very long message cannot block the ones behind it. `in_room` names the
/// room in each row (`wait`).
pub(super) fn print_capped(
    room: &str,
    messages: &[klatch::domain::Message],
    (in_room, (max_messages, max_bytes)): (bool, (usize, usize)),
) -> usize {
    let items: Vec<String> = messages
        .iter()
        .map(|m| {
            let mut item = row_in(in_room.then_some(room), m);
            for line in klatch::domain::ref_lines(&m.refs, true) {
                item.push('\n');
                item.push_str(&line);
            }
            item
        })
        .collect();
    let sizes: Vec<usize> = items.iter().map(String::len).collect();
    let shown = klatch::domain::fit_prefix(&sizes, max_messages, max_bytes);
    if klatch::domain::is_reordered(&messages[..shown]) {
        println!("{}", klatch::domain::REORDERED_NOTE);
    }
    for (i, item) in items[..shown].iter().enumerate() {
        if i == 0 && item.len() + 1 > max_bytes {
            let since = messages[0].seq - 1;
            let cut = klatch::domain::cut_to(item, max_bytes - 1, |n| {
                format!(
                    " [truncated, {n} more bytes; run `klatch history {room} --since {since}` for all of it]"
                )
            });
            println!("{cut}");
        } else {
            println!("{item}");
        }
    }
    shown
}

/// `print_capped` for `--json` (#3097): each row names its room first. Returns how many were printed.
fn print_capped_json(
    room: &str,
    messages: &[klatch::domain::Message],
    (max_messages, max_bytes): (usize, usize),
) -> usize {
    let head = format!("{{\"room\":\"{}\",", klatch::domain::json_text(room));
    let rows: Vec<String> = messages
        .iter()
        .map(|m| format!("{head}{}", &m.json_row()[1..]))
        .collect();
    let sizes: Vec<usize> = rows.iter().map(String::len).collect();
    let shown = klatch::domain::fit_prefix(&sizes, max_messages, max_bytes);
    for row in &rows[..shown] {
        println!("{row}");
    }
    shown
}

/// What a wait found in one room, before anything is marked: the messages that woke it, and how far it looked.
pub(super) struct Looked {
    pub(super) found: Vec<klatch::domain::Message>,
    /// The newest seq it looked at, matching or not; what a peeking or filtered wait remembers when it shows all.
    pub(super) seen_to: Option<i64>,
    /// Every seq it looked at, matching or not, in order (#1405): a wait that shows only part of what matched marks the
    /// rest of these seen, and leaves the matches it did not show.
    pub(super) seen: Vec<i64>,
}

/// Without a filter or `--peek` a wait consumes what it shows, like a blocking read. With either, it leaves
/// messages unread (a later read or the hook still shows them) and remembers what it has looked at so it does
/// not wake for the same message twice. Nothing is marked here: `print_woken` marks what it showed (#1390), so a
/// wait that shows a bounded part of a big room leaves the rest unread and unremembered.
pub(super) fn look(
    t: &dyn Transport,
    (room, filter): (&str, &klatch::domain::WaitFilter),
    peek: bool,
    me: &str,
) -> Result<Looked> {
    // an open wait is woken by mail; a filter names what it is waiting for, status lines included (#3248)
    let mail =
        |m: &klatch::domain::Message| !filter.is_open() || klatch::domain::is_mail(m, me, room);
    if filter.is_open() && !peek {
        let mut found = t.read(room, false)?;
        let seen_to = found.last().map(|m| m.seq);
        found.retain(mail);
        let seen = found.iter().map(|m| m.seq).collect();
        return Ok(Looked {
            found,
            seen_to,
            seen,
        });
    }
    let polled = t.wait_poll(room)?;
    let seen_to = polled.iter().map(|m| m.seq).max();
    let seen = polled.iter().map(|m| m.seq).collect();
    Ok(Looked {
        found: polled
            .into_iter()
            .filter(|m| filter.accepts(m) && mail(m))
            .collect(),
        seen_to,
        seen,
    })
}

/// Print the messages that woke a wait; true when there were any. Whole messages in order of importance (asks for the
/// caller, direct messages, messages to it, then the rest in sequence, #1405), at most `WAIT_MAX_MESSAGES` and
/// `WAIT_MAX_BYTES` (#1390); the rest stay unread, are counted, and the next wait shows them. When several rooms have
/// news, the one holding the most important message is shown (the first named on a tie): the others are untouched and
/// the next wait shows them, so a direct message is not kept waiting behind a busier room named before it.
pub(super) fn print_woken(t: &dyn Transport, a: &WaitArgs, waited: u64) -> Result<bool> {
    use klatch::domain::budget::{WAIT_MAX_BYTES, WAIT_MAX_MESSAGES};
    let mut woken = gather_woken(t, a)?;
    let Some(best) = (0..woken.len()).min_by_key(|i| (woken[*i].3[0].0, *i)) else {
        return Ok(false);
    };
    let (room, filter, looked, ranked) = woken.swap_remove(best);
    let Looked { seen, seen_to, .. } = looked;
    let found: Vec<klatch::domain::Message> = ranked.into_iter().map(|(_, m)| m).collect();
    let consuming = filter.is_open() && !a.peek;
    let shown = if a.json {
        print_capped_json(room, &found, (WAIT_MAX_MESSAGES, WAIT_MAX_BYTES))
    } else {
        print_capped(room, &found, (true, (WAIT_MAX_MESSAGES, WAIT_MAX_BYTES)))
    };
    let omitted = &found[shown..];
    print_omitted(a, room, omitted, consuming);
    mark_woken(
        t,
        (room, consuming),
        (&found[..shown], omitted),
        (seen_to, seen),
    )?;
    // a wait that consumed what it returned hands the dm help over itself; a peek or a filter leaves the messages
    // unread, so the hook digest carries it (#1209)
    if a.json {
        return Ok(true);
    }
    if consuming {
        print_after_consuming(t, a, (room, &found[..shown]), waited);
    }
    eprintln!("{DATA_RULE}");
    Ok(true)
}

fn print_omitted(a: &WaitArgs, room: &str, omitted: &[klatch::domain::Message], consuming: bool) {
    if omitted.is_empty() {
        return;
    }
    if a.json {
        println!("{{\"more\":{}}}", omitted.len());
    } else {
        println!(
            "{}",
            wait_omitted_note(room, omitted, consuming, a.caller.0)
        );
    }
}

/// What follows the messages a wait consumed: the dm help, then the asks note.
fn print_after_consuming(
    t: &dyn Transport,
    a: &WaitArgs,
    (room, shown): (&str, &[klatch::domain::Message]),
    waited: u64,
) {
    for line in dm_help_lines(t, a.caller.0, room, shown) {
        println!("{line}");
    }
    // the cycle was said before the wait began (#273); the rest is derived from the room now (#789)
    let now = a.caller.1 + waited as i64;
    for line in asks_note_lines(t, (a.caller.0, now), (room, true), false) {
        println!("{line}");
    }
}

/// The line that says how many matches a wait left out and how to get them.
fn wait_omitted_note(
    room: &str,
    omitted: &[klatch::domain::Message],
    consuming: bool,
    me: &str,
) -> String {
    let run = if consuming {
        format!("run `klatch wait {room}`")
    } else {
        "run the same `klatch wait` again".to_string()
    };
    let you = mention_note(omitted, me);
    format!(
        "[{room}: {} more messages not shown{you}; {run} for the next ones]",
        omitted.len()
    )
}

/// Only what was shown is marked: a consuming wait marks it read, a peeking or filtered one remembers it (all it looked
/// at when it showed every match). What was shown need not be a prefix (#1405): the position moves over the contiguous
/// run and the seqs beyond it are remembered, so the next wait shows the rest once, in order of importance.
fn mark_woken(
    t: &dyn Transport,
    (room, consuming): (&str, bool),
    (shown, omitted): (&[klatch::domain::Message], &[klatch::domain::Message]),
    (seen_to, seen): (Option<i64>, Vec<i64>),
) -> Result<()> {
    let shown_seqs: Vec<i64> = shown.iter().map(|m| m.seq).collect();
    if consuming {
        t.mark_shown(room, klatch::store::Shown::Read, &shown_seqs)?;
    } else if omitted.is_empty() {
        let last = shown_seqs.iter().copied().max().unwrap_or(0);
        t.wait_seen(room, seen_to.unwrap_or(last).max(last))?;
    } else {
        // everything looked at except the matches that were not shown counts as seen
        let held: std::collections::HashSet<i64> = omitted.iter().map(|m| m.seq).collect();
        let seen_now: Vec<i64> = seen.into_iter().filter(|s| !held.contains(s)).collect();
        t.mark_shown(room, klatch::store::Shown::Wait, &seen_now)?;
    }
    Ok(())
}

/// One room that has news: its name, filter, what was looked at, and the found messages ranked by importance.
type Woken<'a> = (
    &'a String,
    &'a klatch::domain::WaitFilter,
    Looked,
    Vec<(klatch::domain::Importance, klatch::domain::Message)>,
);

/// Look in every room of the wait. A room with nothing new remembers how far it looked; a room with news is ranked.
fn gather_woken<'a>(t: &dyn Transport, a: &WaitArgs<'a>) -> Result<Vec<Woken<'a>>> {
    let mut woken = Vec::new();
    for (room, filter) in a.rooms {
        let looked = look(t, (room, filter), a.peek, a.caller.0)?;
        if looked.found.is_empty() {
            if let Some(last) = looked.seen_to {
                t.wait_seen(room, last)?;
            }
            continue;
        }
        let ranked = t.rank(room, looked.found.clone())?;
        woken.push((room, filter, looked, ranked));
    }
    Ok(woken)
}

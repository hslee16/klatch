//! `klatch find` (#239, #2020): earlier answered asks and questions that look like the text, read only.

use super::*;

/// How many matches `klatch find` prints; the rest are counted.
pub(super) const FIND_MAX_SHOWN: usize = 10;
/// The most messages `klatch find` looks through, the newest ones, so a very long room cannot make one command run on.
pub(super) const FIND_MAX_MESSAGES: usize = 5000;

/// The messages `find` looks through (#2020): the room's newest `cap` seqs, oldest first among them, so a recent
/// answer is never cut off by an old room. Returns them and whether older messages were left out.
fn find_window(
    t: &dyn Transport,
    room: &str,
    cap: usize,
) -> Result<(Vec<klatch::domain::Message>, bool)> {
    let newest = t.history(
        room,
        klatch::gateway::HistoryRange {
            since: None,
            last: Some(1),
        },
    )?;
    let Some(head) = newest.messages.last().map(|m| m.seq) else {
        return Ok((Vec::new(), false));
    };
    let start = (head - cap as i64).max(0);
    let mut messages = Vec::new();
    let mut since = start;
    loop {
        let page = t.history(
            room,
            klatch::gateway::HistoryRange {
                since: Some(since),
                last: None,
            },
        )?;
        let Some(last) = page.messages.last().map(|m| m.seq) else {
            break;
        };
        since = last;
        messages.extend(page.messages);
        if page.more == 0 {
            break;
        }
    }
    Ok((messages, start > 0))
}

/// `klatch find ROOM TEXT` (#239): earlier answered asks and questions that look like TEXT, read only (it pages `history`).
pub(super) fn find(t: &dyn Transport, room: &str, text: &str) -> Result<()> {
    if text.trim().is_empty() {
        bail!("give some text to look for: `klatch find ROOM TEXT`");
    }
    let (messages, short) = find_window(t, room, FIND_MAX_MESSAGES)?;
    let found = klatch::domain::find_answered(&messages, text);
    let note = messages.first().filter(|_| short).map(|m| {
        format!(
            "klatch: searched only the newest {} messages of {room} (from #{}); older ones were not searched.",
            messages.len(),
            m.seq
        )
    });
    if found.is_empty() {
        eprintln!("klatch: no answered ask or question in {room} looks like that.");
        if let Some(n) = &note {
            eprintln!("{n}");
        }
        return Ok(());
    }
    eprintln!("{DATA_RULE}");
    for a in found.iter().take(FIND_MAX_SHOWN) {
        let closed = a
            .closed
            .filter(|c| *c != klatch::domain::CloseOutcome::Unspecified)
            .map_or(String::new(), |c| format!(" ({})", c.word()));
        let kind = if a.question { " question" } else { "" };
        println!(
            "#{}{kind} {} [{}] answered by {} (#{}){}: {}{} => {}",
            a.seq,
            a.sender,
            a.why,
            a.answer_by,
            a.answer_seq,
            closed,
            body_flat(&a.text),
            klatch::domain::refs_mark(&a.refs),
            body_flat(&a.answer)
        );
    }
    if found.len() > FIND_MAX_SHOWN {
        println!(
            "[{} more matches not shown; narrow the text]",
            found.len() - FIND_MAX_SHOWN
        );
    }
    if let Some(n) = &note {
        eprintln!("{n}");
    }
    Ok(())
}

#[cfg(test)]
mod find_window_tests {
    use super::*;
    use klatch::gateway::SystemClock;
    use klatch::store::SqliteStore;
    use std::rc::Rc;

    fn room_of(n: usize) -> Box<dyn Transport> {
        let store = SqliteStore::open_in_memory().unwrap();
        let g = Rc::new(Gateway::new(store, SystemClock, AllowAll));
        let t: Box<dyn Transport> = Box::new(Direct::new(g, Principal::unattributed("alice")));
        t.join("r").unwrap();
        for i in 0..n {
            t.post("r", &format!("filler {i}")).unwrap();
        }
        t
    }

    /// #2020: a room longer than the cap still shows its newest messages, and says it stopped short.
    #[test]
    fn a_room_past_the_cap_is_read_from_its_newest_end() {
        let t = room_of(30);
        let (messages, short) = find_window(t.as_ref(), "r", 10).unwrap();
        assert_eq!(messages.len(), 10);
        assert_eq!(messages.last().unwrap().body, "filler 29");
        assert!(short);
    }

    #[test]
    fn a_room_within_the_cap_is_read_whole_and_not_marked_short() {
        let t = room_of(10);
        let (messages, short) = find_window(t.as_ref(), "r", 10).unwrap();
        assert_eq!(messages.len(), 10);
        assert_eq!(messages[0].body, "filler 0");
        assert!(!short);
    }
}

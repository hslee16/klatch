//! `klatch find` (#239, #2020): earlier answered asks and questions that look like the text, read only.

use super::*;
use klatch::domain::budget::{FIND_MAX_MESSAGES, FIND_MAX_SHOWN};
use klatch::gateway::find_window;

/// `klatch find ROOM TEXT` (#239): earlier answered asks and questions that look like TEXT, read only (it pages `history`).
pub(super) fn find(t: &dyn Transport, room: &str, text: &str) -> Result<()> {
    if text.trim().is_empty() {
        bail!("give some text to look for: `klatch find ROOM TEXT`");
    }
    let (messages, short) = find_window(FIND_MAX_MESSAGES, |range| t.history(room, range))?;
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
        println!("{}", klatch::domain::answered_line(a));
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

    fn window(t: &dyn Transport, cap: usize) -> (Vec<klatch::domain::Message>, bool) {
        find_window(cap, |range| t.history("r", range)).unwrap()
    }

    /// #2020: a room longer than the cap still shows its newest messages, and says it stopped short.
    #[test]
    fn a_room_past_the_cap_is_read_from_its_newest_end() {
        let t = room_of(30);
        let (messages, short) = window(t.as_ref(), 10);
        assert_eq!(messages.len(), 10);
        assert_eq!(messages.last().unwrap().body, "filler 29");
        assert!(short);
    }

    #[test]
    fn a_room_within_the_cap_is_read_whole_and_not_marked_short() {
        let t = room_of(10);
        let (messages, short) = window(t.as_ref(), 10);
        assert_eq!(messages.len(), 10);
        assert_eq!(messages[0].body, "filler 0");
        assert!(!short);
    }
}

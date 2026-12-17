//! `find` (#239, #2853): the answered asks and questions of a room that look like a text, over what `history` shows the
//! caller and nothing else. Both the direct command (over its transport) and the wire `find` method go through here, so a
//! keyless worker sees what a keyed one sees.

use super::*;
use crate::domain::budget::FIND_MAX_MESSAGES;
use crate::domain::{AnsweredAsk, find_answered};

/// What `find` found, newest ask first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub matches: Vec<AnsweredAsk>,
    /// How many messages were looked through.
    pub searched: usize,
    /// The first seq looked at, only when older messages were left out.
    pub from: Option<i64>,
}

/// The messages `find` looks through (#2020): the room's newest `cap` seqs, oldest first among them, so a recent
/// answer is never cut off by an old room. `page` is a `history` of that room. Returns them and whether older messages
/// were left out.
pub fn find_window(
    cap: usize,
    page: impl Fn(HistoryRange) -> Result<History>,
) -> Result<(Vec<Message>, bool)> {
    let newest = page(HistoryRange {
        since: None,
        last: Some(1),
    })?;
    let Some(head) = newest.messages.last().map(|m| m.seq) else {
        return Ok((Vec::new(), false));
    };
    let start = (head - cap as i64).max(0);
    let mut messages = Vec::new();
    let mut since = start;
    loop {
        let next = page(HistoryRange {
            since: Some(since),
            last: None,
        })?;
        let Some(last) = next.messages.last().map(|m| m.seq) else {
            break;
        };
        since = last;
        messages.extend(next.messages);
        if next.more == 0 {
            break;
        }
    }
    Ok((messages, start > 0))
}

impl<S: Store> Gateway<S> {
    /// The matches for `text` in `room`, as `who` may see them: every row comes from `history`, so its membership,
    /// clearance, label and hidden-row rules apply and nothing is read any other way. Moves no cursor.
    pub fn find_answered_in(&self, who: &Principal, room: &str, text: &str) -> Result<Found> {
        let (messages, short) =
            find_window(FIND_MAX_MESSAGES, |range| self.history(who, room, range))?;
        Ok(Found {
            matches: find_answered(&messages, text),
            searched: messages.len(),
            from: messages.first().filter(|_| short).map(|m| m.seq),
        })
    }
}

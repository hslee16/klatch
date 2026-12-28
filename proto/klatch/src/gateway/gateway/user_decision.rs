//! Recording the human's answer to a `decision:` ask (#3253, `domain::user_decision`).
use super::{Gateway, HistoryRange, check_member};
use crate::domain::{Attribution, Principal, Result, USER_DECISION_KIND, is_open_decision};
use crate::store::Store;

/// What became of one `D<N>:` line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decided {
    /// Recorded in this room.
    In(String),
    /// No room of the caller holds an open `decision:` ask of that number.
    NotOpen,
    /// More than one does, so nothing was recorded.
    Ambiguous(Vec<String>),
}

impl<S: Store> Gateway<S> {
    /// Record `words` as the user's decision on open ask `ask`, found among the caller's rooms. For the prompt hook
    /// only. A credentialed caller is a launched worker whose prompts an agent writes, so it records nothing.
    pub fn record_user_decision(&self, who: &Principal, ask: i64, words: &str) -> Result<Decided> {
        check_member(who)?;
        self.check_own_record_live(who)?;
        if who.attribution == Attribution::Verified || ask < 1 {
            return Ok(Decided::NotOpen);
        }
        let mut open = Vec::new();
        for room in self.rooms(who)? {
            if self.holds_open_decision(who, &room, ask)? {
                open.push(room);
            }
        }
        let [room] = open.as_slice() else {
            return Ok(if open.is_empty() {
                Decided::NotOpen
            } else {
                Decided::Ambiguous(open)
            });
        };
        let body = format!("answer to #{ask}: my user decided (from a user prompt): {words}");
        let mark = super::Handoff {
            kind: USER_DECISION_KIND,
            payload: Some(words),
        };
        self.post_and_route(who, (room, &body, None), Some(&mark))?;
        Ok(Decided::In(room.clone()))
    }

    /// Whether `room` holds ask `ask` of the decision class and nobody closed it, reading from that ask onward.
    fn holds_open_decision(&self, who: &Principal, room: &str, ask: i64) -> Result<bool> {
        let mut since = ask - 1;
        let mut seen = Vec::new();
        loop {
            let range = HistoryRange {
                since: Some(since),
                last: None,
            };
            let page = self.history(who, room, range)?;
            let Some(last) = page.messages.last().map(|m| m.seq) else {
                break;
            };
            since = last;
            seen.extend(page.messages);
            if page.more == 0 {
                break;
            }
        }
        Ok(is_open_decision(&seen, ask))
    }
}

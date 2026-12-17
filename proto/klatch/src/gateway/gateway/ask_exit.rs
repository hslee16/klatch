//! A member leaves an `ask-N` working room when its ask closes (#2973), so its hooks stop walking it. Leaving is only
//! that: the membership row, its cursors and what the member may read are unchanged. A member with something of its
//! own still there stays until a hook finds it handled, and comes back when something is directed at it.

use super::delivery::{BROADCAST, BROADCAST_KIND};
use super::*;
use crate::domain::delivery::TRACK_EXPIRY_SECS;

const PREFIX: &str = "ask-";

/// How many queued crossings are looked through for one of the member's.
const REVIEWS_LOOKED_AT: usize = 1000;

/// The ask number of a working room.
fn ask_number(room: &str) -> Option<i64> {
    room.strip_prefix(PREFIX)?.parse().ok()
}

/// What the store says of the asks numbered like a working room. Every room numbers its own messages, so `ask-3`
/// belongs to every ask 3 there is.
#[derive(PartialEq)]
enum AskState {
    Open,
    Closed,
    Unknown,
}

impl<S: Store> Gateway<S> {
    /// What a post does to the working rooms. The post is stored already, so a failure here is swallowed: at worst a
    /// member stays in a room it could have left.
    pub(super) fn ask_exits_after_post(&self, room: &str, (body, kind): (&str, Option<&str>)) {
        let ended = crate::domain::closed_target(body)
            .or_else(|| crate::domain::answer_target(body))
            .or_else(|| crate::domain::reopen_target(body));
        if let Some(n) = ended {
            let _ = self.settle_ask_room(n);
        }
        if ask_number(room).is_some() {
            let _ = self.call_back(room, (body, kind));
        }
    }

    /// Bring back those a post in a working room is for: everyone for a new ask or question, else who it names.
    fn call_back(&self, room: &str, (body, kind): (&str, Option<&str>)) -> Result<()> {
        let all = crate::domain::is_ask(body)
            || crate::domain::is_question(body)
            || kind == Some(BROADCAST_KIND)
            || crate::domain::mentions(body, BROADCAST);
        for member in self.store.ask_exits_of(room)? {
            if all || crate::domain::mentions(body, &member) {
                self.store.await_ask_exit(room, &member)?;
            }
        }
        Ok(())
    }

    /// Ask `n` may have closed or reopened: leave its working room, or be in it again.
    fn settle_ask_room(&self, n: i64) -> Result<()> {
        let room = format!("{PREFIX}{n}");
        let members = self.store.ask_room_members(&room)?;
        if members.is_empty() {
            return Ok(());
        }
        match self.ask_state(n)? {
            AskState::Open => {
                for member in members {
                    self.store.drop_ask_exit(&room, &member)?;
                }
            }
            AskState::Closed => {
                for member in members {
                    self.store.await_ask_exit(&room, &member)?;
                    self.leave_if_nothing_is_left(&room, &member)?;
                }
            }
            AskState::Unknown => {}
        }
        Ok(())
    }

    fn ask_state(&self, n: i64) -> Result<AskState> {
        let mut state = AskState::Unknown;
        for room in self.store.rooms_with_seq(n)? {
            let asks = self.store.words(&room, &[crate::domain::ASK_PREFIX])?;
            if asks.iter().any(|m| m.seq == n) {
                let open = self.store.open_asks(&room, self.now())?;
                if open.iter().any(|a| a.seq == n) {
                    return Ok(AskState::Open);
                }
                state = AskState::Closed;
            }
        }
        Ok(state)
    }

    /// After the hook walked a room it is waiting to leave: leave it now, or forget about leaving when no ask of its
    /// number is closed.
    pub(super) fn recheck_ask_exit(&self, room: &str, member: &str) -> Result<()> {
        if self.has_something_there(room, member)? {
            return Ok(());
        }
        let state = match ask_number(room) {
            Some(n) => self.ask_state(n)?,
            None => AskState::Unknown,
        };
        if state == AskState::Closed {
            self.leave_if_nothing_is_left(room, member)
        } else {
            self.store.drop_ask_exit(room, member)
        }
    }

    fn leave_if_nothing_is_left(&self, room: &str, member: &str) -> Result<()> {
        // read first: a message that arrives during the checks keeps the member (the store compares)
        let head = self.store.head(room)?;
        if self.has_something_there(room, member)? {
            return Ok(());
        }
        self.store.leave_ask_room(room, member, head, self.now())
    }

    /// A live claim, an open ask or question of the room, a delivery or crossing still to tell of, or directed mail
    /// not yet shown, either way.
    fn has_something_there(&self, room: &str, member: &str) -> Result<bool> {
        let now = self.now();
        let claims = self.store.claims(room, now)?;
        Ok(claims.iter().any(|c| c.owner == member)
            || !self.store.open_asks(room, now)?.is_empty()
            || !self.store.open_questions(room, now, false)?.is_empty()
            || !self.store.untold_attempts(room, member)?.is_empty()
            || self.has_crossing_waiting(room, member)?
            || self.has_unshown_mail(room, member)?)
    }

    fn has_crossing_waiting(&self, room: &str, member: &str) -> Result<bool> {
        let waiting = self.store.unapplied_reviews(REVIEWS_LOOKED_AT)?;
        Ok(waiting
            .iter()
            .any(|r| r.room == room && r.requester == member))
    }

    /// Mail for `member` it has not been shown, or mail it sent lately that the one it names has not been shown (the
    /// sender's delivery lines are told in this room).
    fn has_unshown_mail(&self, room: &str, member: &str) -> Result<bool> {
        let shown: Vec<(String, i64)> = self
            .store
            .member_cursors(room)?
            .into_iter()
            .map(|c| (c.name, c.read.max(c.hook).max(c.polled)))
            .collect();
        let Some(mine) = shown.iter().find(|(n, _)| n == member).map(|(_, s)| *s) else {
            return Ok(false);
        };
        let floor = shown.iter().map(|(_, s)| *s).min().unwrap_or(mine);
        let head = self.store.head(room)?;
        let tracked_from = self.now() - TRACK_EXPIRY_SECS;
        let unseen = self
            .store
            .tail(room, floor, (head - floor).max(0) as usize)?;
        Ok(Self::without_canary(unseen).iter().any(|m| {
            if m.sender == member {
                m.ts > tracked_from
                    && shown
                        .iter()
                        .any(|(n, s)| *s < m.seq && crate::domain::mentions(&m.body, n))
            } else {
                m.seq > mine
                    && (crate::domain::mentions(&m.body, member)
                        || super::delivery::is_broadcast(m))
            }
        }))
    }
}

//! The receiver budget (R22): what a room will take in from one member.

use super::*;

impl<S: Store> Gateway<S> {
    /// The receiver budget (R22): a size cap, a burst limit and a refusal of an identical repeat, each with a stated
    /// reason. Looks only at the room's recent messages.
    /// The size cap alone, checked before the scrub floor reads the text so the floor never reads more than a post
    /// may hold (#1825).
    pub(super) fn check_post_size(&self, body: &str) -> Result<()> {
        use crate::domain::budget::*;
        if body.len() > MAX_POST_BYTES {
            return Err(Error::Invalid(format!(
                "message too large: {} bytes, at most {MAX_POST_BYTES}; put the detail in a file and post where it is",
                body.len()
            )));
        }
        Ok(())
    }

    pub(super) fn check_budget(&self, who: &Principal, room: &str, body: &str) -> Result<()> {
        use crate::domain::budget::*;
        self.check_post_size(body)?;
        let now = self.now();
        let mine = self.recent_by(&who.member, room)?;
        for m in &mine {
            if now - m.ts < DUPLICATE_WINDOW_SECS && m.body.trim() == body.trim() {
                return Err(Error::Invalid(format!(
                    "same as your message #{} posted {}s ago; say something new or do not repeat it",
                    m.seq,
                    crate::domain::secs_between(now, m.ts)
                )));
            }
        }
        match burst_wait(&mine, now) {
            None => Ok(()),
            Some(wait) => Err(Error::Invalid(format!(
                "too many posts: at most {MAX_POSTS_PER_WINDOW} posts in {BURST_WINDOW_SECS} seconds in one room; wait {wait}s"
            ))),
        }
    }

    /// The seconds until `member` may post in `room` again under the burst limit (at most `MAX_POSTS_PER_WINDOW` in
    /// `BURST_WINDOW_SECS` in one room), or none when it may now. A look only: a crossing release waits on it (#2527)
    /// and never applies the refusal of an identical repeat, because judges that redact to a placeholder make
    /// identical released bodies normal.
    pub(super) fn room_burst_wait(&self, member: &str, room: &str) -> Result<Option<i64>> {
        Ok(burst_wait(&self.recent_by(member, room)?, self.now()))
    }

    /// The messages `member` posted in `room` within the budget windows, among the room's most recent ones.
    fn recent_by(&self, member: &str, room: &str) -> Result<Vec<crate::domain::Message>> {
        use crate::domain::budget::*;
        let now = self.now();
        let head = self.store.head(room)?;
        let recent = self.store.tail(
            room,
            (head - RECENT_LOOKBACK).max(0),
            RECENT_LOOKBACK as usize,
        )?;
        Ok(recent
            .into_iter()
            .filter(|m| {
                m.sender == member && now - m.ts < BURST_WINDOW_SECS.max(DUPLICATE_WINDOW_SECS)
            })
            .collect())
    }
}

/// Seconds to wait when `mine` (one member's recent posts in one room) already holds the burst limit's worth in the
/// window, else none.
fn burst_wait(mine: &[crate::domain::Message], now: i64) -> Option<i64> {
    use crate::domain::budget::*;
    let in_window: Vec<i64> = mine
        .iter()
        .filter(|m| now - m.ts < BURST_WINDOW_SECS)
        .map(|m| m.ts)
        .collect();
    if in_window.len() < MAX_POSTS_PER_WINDOW {
        return None;
    }
    let oldest = in_window.iter().copied().min().unwrap_or(now);
    Some((BURST_WINDOW_SECS - (now - oldest)).max(1))
}

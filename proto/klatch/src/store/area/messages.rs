//! The `MessageStore` area of the store seam; `Store` in the parent module combines every area.

use crate::domain::{Attribution, Message, Posted, Result};
use crate::store::{NewMessage, Seat, Seq};

/// Which position of a member a set of shown seqs belongs to (#1405): the read cursor, or the wait position of a peeking
/// or filtered wait (a wait looks past what the member read, and remembers what it looked at).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shown {
    Read,
    Wait,
}

pub trait MessageStore {
    /// Join a room (idempotent). Unread starts at the beginning of history.
    fn join(&self, room: &str, member: &str, now: i64) -> Result<()>;

    /// Give `member` a seat in `room` on another member's act (the recipient of a direct message, #2326). It is not
    /// presence: a new seat is joined at `now` with a last-seen of 0 (never seen here), and an existing seat is left
    /// exactly as it is. No claim is renewed. The default is an error: a store must not fall back to `join`.
    fn seat(&self, _at: Seat, _now: i64) -> Result<()> {
        super::unsupported("seating a member")
    }

    /// Append a message, recording whether its sender was proven and the label it is posted under; also marks
    /// the sender as present. Returns its unique id and its per-room `seq` (dense, starting at 1).
    fn post_as(&self, message: &NewMessage, now: i64) -> Result<Posted>;

    /// `post_as` for a sender that is not proven, under the lowest label: the cautious default. The gateway
    /// never uses this; it passes the caller's real attribution.
    fn post(&self, at: Seat, body: &str, now: i64) -> Result<Posted> {
        let message = NewMessage::new(
            (at.room, at.member),
            Attribution::Unattributed,
            "public",
            body,
        );
        self.post_as(&message, now)
    }

    /// Messages from others after the member's cursor. `advance` moves the cursor to the room's end.
    fn read(&self, at: Seat, advance: bool, now: i64) -> Result<Vec<Message>>;

    /// The times of `member`'s posts at or after `since`, in every room, oldest first (the rate limit, #187). The
    /// default is an error (#485): a store that cannot count posts must not say there were none, or no limit trips.
    fn posts_since(&self, _member: &str, _since: i64) -> Result<Vec<i64>> {
        super::unsupported("post times")
    }

    /// Messages from others past both the read cursor and the member's wait position. Changes no cursor, but
    /// refreshes the member's presence, as a read does.
    /// The default is `read` without advancing, which has no wait position.
    fn wait_poll(&self, at: Seat, now: i64) -> Result<Vec<Message>> {
        self.read(at, false, now)
    }

    /// What `read(at, false, now)` returns, for a reader that only looks (the librarian, #499): it must not refresh
    /// the reader's presence, join it to the room or move a cursor. The default is a non-advancing `read`, which
    /// refreshes presence; a store that can look without touching anything overrides it.
    fn look(&self, at: Seat, now: i64) -> Result<Vec<Message>> {
        self.read(at, false, now)
    }

    /// Remember that a wait has looked at the room up to `seq` (forward only), so the next wait does not wake for
    /// the same messages. The read cursor is untouched: the messages stay unread. The default remembers nothing.
    fn wait_seen(&self, _at: Seat, _seq: Seq, _now: i64) -> Result<()> {
        Ok(())
    }

    /// Messages from others past both the read cursor and the member's wake position (what a watcher has already
    /// pointed at). Changes no position; refreshes presence. The default is `read` without advancing.
    fn wake_poll(&self, at: Seat, now: i64) -> Result<Vec<Message>> {
        self.read(at, false, now)
    }

    /// Remember that a watcher pointed at the room up to `seq` (forward only). True when this call moved the position,
    /// so of two watchers looking at once only one announces (#3180). The default remembers nothing, so it is always true.
    fn wake_seen(&self, _at: Seat, _seq: Seq, _now: i64) -> Result<bool> {
        Ok(true)
    }

    /// Messages from others that a hook has not shown yet, for the member's hook only. Remembers what it
    /// returned so the next hook call does not repeat it, but leaves the member's read cursor alone, so a
    /// message a hook showed can still be read once with `read` (#198). The default advances the read cursor.
    fn hook_read(&self, at: Seat, now: i64) -> Result<Vec<Message>> {
        self.read(at, true, now)
    }

    /// Messages with `seq` greater than `after_seq`, oldest first, at most `limit`, from every sender
    /// (including the caller, so `seq` has no gaps). No cursor and no presence side effects.
    fn tail(&self, room: &str, after_seq: i64, limit: usize) -> Result<Vec<Message>>;

    /// Every message of the room whose body starts with one of `prefixes` (exactly, case included), oldest first,
    /// at any depth in the log. The boards fold words (tasks, pull requests) that can be older than any window a
    /// `tail` reads, so they ask for the words alone. No cursor and no presence side effects. The default pages
    /// through `tail`; a store with an index or a query overrides it. The prefix is matched on the text the caller
    /// would read, so a sealed body counts for a caller that holds its label's key and never for one that does not
    /// (#2124).
    fn words(&self, room: &str, prefixes: &[&str]) -> Result<Vec<Message>> {
        let mut found = Vec::new();
        if prefixes.is_empty() {
            return Ok(found);
        }
        let mut after = 0;
        loop {
            let page = self.tail(room, after, 5000)?;
            let Some(last) = page.last().map(|m| m.seq) else {
                return Ok(found);
            };
            after = last;
            found.extend(
                page.into_iter()
                    .filter(|m| prefixes.iter().any(|p| m.body.starts_with(p))),
            );
        }
    }

    /// The words the open asks of a room are folded from: `words` for the ask words, where a store with state about
    /// ended asks may leave theirs out (#2973). Folding either must give the same open asks.
    fn open_ask_words(&self, room: &str) -> Result<Vec<Message>> {
        self.words(room, &crate::domain::ASK_WORDS)
    }

    /// The words the questions of a room are folded from: `words` for the question words, where a store with state
    /// about ended asks may leave out what cannot matter to a question (#2973). Folding either must give the same
    /// questions.
    fn question_words(&self, room: &str) -> Result<Vec<Message>> {
        self.words(room, &crate::domain::QUESTION_WORDS)
    }

    /// A number that differs from an earlier answer whenever another connection committed in between (#616). It says
    /// only that something changed, never what, so it reveals nothing a poll would not check. The default has none,
    /// and a waiter then polls on a timer.
    fn change_token(&self) -> Option<u64> {
        None
    }

    /// The room that holds the message with this global id (#1328), or `None` when no message has it. A read only,
    /// and it answers with the room name alone, never a body, a sender, a label or a count. The default is an error, never
    /// `None` (#485): a store that cannot look a message up must not let the label rule pass as if no message had it.
    fn message_room(&self, _id: &str) -> Result<Option<String>> {
        super::unsupported("message rooms")
    }

    /// The highest `seq` in a room, 0 when it is empty.
    fn head(&self, room: &str) -> Result<i64>;

    /// Move a member's read cursor forward to `seq`, never backward and never past the room's head.
    fn advance_cursor(&self, at: Seat, seq: Seq, now: i64) -> Result<()>;

    /// Record that a view showed these messages (#1405), which need not be a prefix of what is unread: a capped view puts
    /// what matters first. The position of `channel` moves over the longest run of messages from others, starting at
    /// its current value, that were all shown (this call or an earlier one); the seqs shown beyond that run are
    /// remembered, so no later read, wait or hook repeats them, and are forgotten as soon as the position passes them.
    /// Nothing that was not named here is ever marked. A seq that is not an unread message of another member is
    /// ignored. The default knows only the prefix case: it moves the read cursor over a shown prefix and refuses a set
    /// that has a gap, because it could not remember it.
    fn mark_shown(&self, at: Seat, channel: Shown, seqs: &[Seq], now: i64) -> Result<()> {
        let unread: Vec<i64> = self.look(at, now)?.iter().map(|m| m.seq).collect();
        let shown: std::collections::BTreeSet<i64> = seqs.iter().map(|s| s.0).collect();
        let prefix = unread.iter().take_while(|s| shown.contains(s)).count();
        if shown
            .iter()
            .any(|s| unread.contains(s) && !unread[..prefix].contains(s))
        {
            return super::unsupported("messages shown out of order");
        }
        match (channel, unread[..prefix].last()) {
            (Shown::Read, Some(last)) => self.advance_cursor(at, Seq(*last), now),
            (Shown::Wait, Some(last)) => self.wait_seen(at, Seq(*last), now),
            _ => Ok(()),
        }
    }
}

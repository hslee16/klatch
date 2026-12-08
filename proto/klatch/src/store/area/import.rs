//! The storage-level import (#1217). It is deliberately not an area of `Store`: the gateway, the server and every
//! agent-facing path are bound by `Store`, so they cannot name it. Only code that holds a concrete store (a backend
//! migration, an archive restore) can.

use crate::domain::{Message, Posted, Result};

pub trait ImportStore {
    /// Append `message` to `room` with the id, seq, time, sender, attribution, label, kind, body and payload it had.
    /// Not everything is carried: `advisory`, `scope` and `refs` are not stored columns, so the store leaves them unset
    /// on an imported message. It is refused (`Error::Invalid`, nothing written) when the id is empty, over 64
    /// characters, outside the alphabet the store mints ids from (`0-9` and upper case `A-Z` without I, L, O, U) or
    /// already used anywhere in the store, when the label is empty, when the kind is `archived`, when the body or
    /// payload is the placeholder a read yields for a sealed text the reader holds no key for, when the time is
    /// negative or more than five minutes ahead of the clock, or when `message.seq` is not the room's next seq, so a
    /// replay in order keeps the log dense and ordered. It marks nobody present and moves no cursor: an import restores
    /// history, it is not a member acting. An importer must read the source with the label key; a placeholder is refused, not stored.
    fn import_message(&self, room: &str, message: &Message) -> Result<Posted>;

    /// Import `messages` into `room` in order, all in one transaction (#1579): every rule of `import_message` applies
    /// to each message, in sequence (so each seq must follow the one before it, and an id repeated inside the batch is
    /// refused). The first failure is `Error::Invalid` and nothing from the batch is written. An empty batch is a no-op.
    fn import_messages(&self, room: &str, messages: &[Message]) -> Result<Vec<Posted>>;

    /// Restore `member`'s read cursor in `room` to `seq` (#1579), the only member state a migration or restore carries:
    /// claims and asks expire by TTL and are not restored. Import the room's messages first: a `seq` above the room's
    /// head is refused (`Error::Invalid`, nothing written), so a cursor can never point past a message that was not
    /// imported, and so is a negative `seq` or a member name that is not a valid name. The cursor only moves forward
    /// (a replay, or a lower value than the member already has, changes nothing), so the call is idempotent. A member
    /// who is not in the room gets a member row joined at `now` (the restore time, which pruning ages it from) with a
    /// last-seen of `NEVER_SEEN`: the copy is not the member running something (#2423). A member already in the room
    /// keeps its join and last-seen times.
    fn import_cursor(&self, room: &str, member: &str, seq: i64, now: i64) -> Result<()>;
}

//! The SQLite side of the storage-level import (#1217).

use super::super::rows::attribution_text;
use super::super::seal::sealed_note;
use super::super::{SqliteStore, be};
use crate::domain::{Error, Message, Posted, Result};
use crate::store::ImportStore;
use rusqlite::params;

/// The longest id accepted: the minted ids are 26 characters; the margin is for ids another backend minted.
const MAX_ID: usize = 64;

/// How far past the clock an imported time may be: a small allowance for clock skew between machines (5 minutes). A
/// later time would count against its sender's rate limit and never be archived (#1580).
const MAX_FUTURE_SECS: i64 = 300;

/// The characters the store mints ids from (Crockford base32, upper case, no I, L, O or U; see `store/ids.rs`).
const ID_ALPHABET: &[u8] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

fn check(message: &Message) -> Result<()> {
    let id = &message.id;
    if id.is_empty() || id.len() > MAX_ID || !id.bytes().all(|b| ID_ALPHABET.contains(&b)) {
        return Err(Error::Invalid(
            "an imported message needs an id from the store's id alphabet (0-9 and upper case A-Z without I, L, O, U)"
                .into(),
        ));
    }
    if message.label.is_empty() {
        return Err(Error::Invalid("an imported message needs a label".into()));
    }
    if message.kind.as_deref() == Some("archived") {
        return Err(Error::Invalid(
            "an imported message cannot have the archived kind (it would be a tombstone with no archive)".into(),
        ));
    }
    let note = sealed_note(&message.label);
    if message.body == note || message.payload.as_deref() == Some(note.as_str()) {
        return Err(Error::Invalid(
            "an imported message holds a sealed placeholder, not the text (read it with the label key)".into(),
        ));
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    if message.ts < 0 || message.ts > now.saturating_add(MAX_FUTURE_SECS) {
        return Err(Error::Invalid(
            "an imported message needs a time from 0 to five minutes ahead of now".into(),
        ));
    }
    Ok(())
}

impl SqliteStore {
    /// Insert one already-checked message; the caller holds the write transaction.
    fn import_one(&self, room: &str, message: &Message) -> Result<Posted> {
        let label = message.label.as_str();
        let (next, taken): (i64, bool) = self
            .conn
            .query_row(
                "SELECT (SELECT COALESCE(MAX(seq),0)+1 FROM messages WHERE room=?1),
                        EXISTS(SELECT 1 FROM messages WHERE mid=?2)",
                params![room, message.id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(be)?;
        if taken {
            return Err(Error::Invalid(
                "that message id is already in the store".into(),
            ));
        }
        if message.seq != next {
            return Err(Error::Invalid(format!(
                "the next seq of this room is {next}"
            )));
        }
        let id = message.id.as_str();
        let body = self.seal_text((label, id, "body"), &message.body)?;
        let payload = match message.payload.as_deref() {
            Some(p) => Some(self.seal_text((label, id, "payload"), p)?),
            None => None,
        };
        self.exec(
            "INSERT INTO messages(room,seq,mid,sender,member,body,ts,attribution,label,kind,payload) VALUES(?1,?2,?3,?4,?4,?5,?6,?7,?8,?9,?10)",
            params![room, next, id, message.sender, body, message.ts, attribution_text(message.attribution), label, message.kind, payload],
        )?;
        super::super::settled::added(&self.conn, room, &message.body)?;
        Ok(Posted {
            id: message.id.clone(),
            seq: next,
        })
    }
}

impl ImportStore for SqliteStore {
    fn import_message(&self, room: &str, message: &Message) -> Result<Posted> {
        check(message)?;
        self.immediate(|| self.import_one(room, message))
    }

    fn import_messages(&self, room: &str, messages: &[Message]) -> Result<Vec<Posted>> {
        for m in messages {
            check(m)?;
        }
        if messages.is_empty() {
            return Ok(Vec::new());
        }
        // one immediate transaction: the first failure rolls every earlier insert back
        self.immediate(|| messages.iter().map(|m| self.import_one(room, m)).collect())
    }

    fn import_cursor(&self, room: &str, member: &str, seq: i64, now: i64) -> Result<()> {
        if !crate::domain::valid_name(member) {
            return Err(Error::Invalid(
                "an imported cursor needs a valid member name".into(),
            ));
        }
        if seq < 0 {
            return Err(Error::Invalid(
                "an imported cursor cannot be negative".into(),
            ));
        }
        self.immediate(|| {
            let head: i64 = self
                .conn
                .query_row(
                    "SELECT COALESCE(MAX(seq),0) FROM messages WHERE room=?1",
                    params![room],
                    |r| r.get(0),
                )
                .map_err(be)?;
            if seq > head {
                return Err(Error::Invalid(
                    "a cursor cannot pass the room's last imported message".into(),
                ));
            }
            self.exec(
                "INSERT INTO members(room,name,joined,last_seen,last_seq,muted)
                 VALUES(?1,?2,?4,0,?3,?5)
                 ON CONFLICT(room,name) DO UPDATE SET last_seq=MAX(last_seq,?3)",
                params![
                    room,
                    member,
                    seq,
                    now,
                    super::super::exec::starts_muted(room)
                ],
            )?;
            Ok(())
        })
    }
}

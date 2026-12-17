//! Which working rooms of asks a member left, or is to leave (#2973). The membership row stays, so its cursors and
//! what its holder may read are unchanged; this table only says which rooms a hook no longer walks. Like the word
//! index it is outside the schema version, so an older klatch still opens the store. Its triggers hold for that klatch
//! too: a post or a claim brings back a member that had left, and a removed membership takes its row with it.

use super::SqliteStore;
use super::schema::has_table;
use crate::domain::Result;
use rusqlite::{Connection, params};

/// `gone` is 1 for a member that left and 0 for one still to leave. The members of the working rooms of a store that
/// gets the table are all to be looked at once, since their asks may have closed before.
const SQL: &str = "BEGIN IMMEDIATE;
CREATE TABLE IF NOT EXISTS ask_room_exits(name TEXT NOT NULL, room TEXT NOT NULL, gone INTEGER NOT NULL, PRIMARY KEY(name,room)) WITHOUT ROWID;
CREATE TRIGGER IF NOT EXISTS ask_exit_by_post AFTER INSERT ON messages BEGIN
  DELETE FROM ask_room_exits WHERE name=NEW.sender AND room=NEW.room AND gone=1; END;
CREATE TRIGGER IF NOT EXISTS ask_exit_by_claim AFTER INSERT ON claims BEGIN
  DELETE FROM ask_room_exits WHERE name=NEW.owner AND room=NEW.room AND gone=1; END;
CREATE TRIGGER IF NOT EXISTS ask_exit_with_member AFTER DELETE ON members BEGIN
  DELETE FROM ask_room_exits WHERE name=OLD.name AND room=OLD.room; END;
INSERT OR IGNORE INTO ask_room_exits(name,room,gone)
  SELECT name,room,0 FROM members WHERE room GLOB 'ask-[0-9]*';
COMMIT;";

/// Make the table if it is missing; a store that cannot take it now still opens, and the next open tries again.
/// Whether the table is there.
pub(super) fn ensure(conn: &Connection) -> bool {
    let there = || has_table(conn, "ask_room_exits").unwrap_or(false);
    if there() {
        return true;
    }
    if conn.execute_batch(SQL).is_err() {
        let _ = conn.execute_batch("ROLLBACK");
    }
    there()
}

impl SqliteStore {
    pub(super) fn do_rooms_in(&self, member: &str) -> Result<Vec<String>> {
        let sql = if self.ask_exits {
            "SELECT room FROM members m WHERE name=?1 AND NOT EXISTS(SELECT 1 FROM ask_room_exits e
                 WHERE e.name=m.name AND e.room=m.room AND e.gone=1) ORDER BY room"
        } else {
            "SELECT room FROM members WHERE name=?1 ORDER BY room"
        };
        self.rows(sql, params![member], |r| r.get(0))
    }

    /// The first column of `sql`, or nothing in a store without the table.
    fn exit_names(&self, sql: &str, of: &str) -> Result<Vec<String>> {
        if !self.ask_exits {
            return Ok(Vec::new());
        }
        self.rows(sql, params![of], |r| r.get(0))
    }

    pub(super) fn do_ask_exits_due(&self, member: &str) -> Result<Vec<String>> {
        self.exit_names(
            "SELECT room FROM ask_room_exits WHERE name=?1 AND gone=0",
            member,
        )
    }

    pub(super) fn do_ask_exits_of(&self, room: &str) -> Result<Vec<String>> {
        self.exit_names("SELECT name FROM ask_room_exits WHERE room=?1", room)
    }

    pub(super) fn do_ask_room_members(&self, room: &str) -> Result<Vec<String>> {
        self.exit_names("SELECT name FROM members WHERE room=?1 ORDER BY name", room)
    }

    /// Run a write of the table, if the store has it.
    fn exit_write(&self, sql: &str, values: impl rusqlite::Params) -> Result<()> {
        if self.ask_exits {
            self.write(sql, values)?;
        }
        Ok(())
    }

    pub(super) fn do_await_ask_exit(&self, room: &str, member: &str) -> Result<()> {
        self.exit_write(
            "INSERT INTO ask_room_exits(name,room,gone) VALUES(?2,?1,0)
                 ON CONFLICT(name,room) DO UPDATE SET gone=0",
            params![room, member],
        )
    }

    pub(super) fn do_leave_ask_room(
        &self,
        room: &str,
        member: &str,
        head: i64,
        now: i64,
    ) -> Result<()> {
        self.exit_write(
            "UPDATE ask_room_exits SET gone=1 WHERE name=?2 AND room=?1
                 AND NOT EXISTS(SELECT 1 FROM messages WHERE room=?1 AND seq>?3)
                 AND NOT EXISTS(SELECT 1 FROM claims WHERE room=?1 AND owner=?2 AND expires>?4)",
            params![room, member, head, now],
        )
    }

    pub(super) fn do_drop_ask_exit(&self, room: &str, member: &str) -> Result<()> {
        self.exit_write(
            "DELETE FROM ask_room_exits WHERE name=?2 AND room=?1",
            params![room, member],
        )
    }

    /// One index probe for each room, not a scan of the messages.
    pub(super) fn do_rooms_with_seq(&self, seq: i64) -> Result<Vec<String>> {
        self.rows(
            "WITH RECURSIVE r(room) AS (SELECT min(room) FROM messages UNION ALL
                 SELECT (SELECT min(room) FROM messages WHERE room>r.room) FROM r WHERE r.room IS NOT NULL)
                 SELECT m.room FROM r JOIN messages m ON m.room=r.room AND m.seq=?1",
            params![seq],
            |r| r.get(0),
        )
    }
}

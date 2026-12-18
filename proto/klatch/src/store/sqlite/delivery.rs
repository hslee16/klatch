//! The delivery attempts table (#2769): one row per retry rung of a tracked message and recipient, and one closing row.
//! Rows hold a room, a number, a name, a time and fixed words, never message text.

use super::SqliteStore;
use super::rows::MESSAGE_COLUMNS;
use super::schema::tracked_message;
use crate::domain::delivery::AttemptRow;
use crate::domain::{Message, Result};
use rusqlite::params;

const COLUMNS: &str = "a.room,a.seq,a.recipient,a.attempt,a.ts,a.path,a.outcome,a.told";

fn from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<AttemptRow> {
    Ok(AttemptRow {
        room: r.get(0)?,
        seq: r.get(1)?,
        recipient: r.get(2)?,
        attempt: r.get(3)?,
        ts: r.get(4)?,
        path: r.get(5)?,
        outcome: r.get(6)?,
        told: r.get::<_, i64>(7)? != 0,
    })
}

impl SqliteStore {
    pub(super) fn do_record_attempt(&self, row: &AttemptRow) -> Result<bool> {
        let n = self.immediate(|| self.exec(
            "INSERT OR IGNORE INTO delivery_attempts(room,seq,recipient,attempt,ts,path,outcome,told) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
            params![
                row.room,
                row.seq,
                row.recipient,
                row.attempt,
                row.ts,
                row.path,
                row.outcome,
                i64::from(row.told)
            ],
        ))?;
        Ok(n > 0)
    }

    pub(super) fn do_attempts_of(
        &self,
        room: &str,
        seq: i64,
        recipient: &str,
    ) -> Result<Vec<AttemptRow>> {
        self.rows(
            &format!(
                "SELECT {COLUMNS} FROM delivery_attempts a WHERE a.room=?1 AND a.seq=?2 AND a.recipient=?3 ORDER BY a.attempt"
            ),
            params![room, seq, recipient],
            from_row,
        )
    }

    pub(super) fn do_tracking_candidates(
        &self,
        (from, to): (i64, i64),
        limit: usize,
    ) -> Result<Vec<(String, Message)>> {
        // the room is read next to the columns `open_message` reads, so it comes last
        // the filter is the one of the partial index `messages_tracked_reply_ts`, which holds the rows in this order (#2973)
        self.rows(
            &format!(
                "SELECT {MESSAGE_COLUMNS},room FROM messages WHERE ts>=?1 AND ts<=?2 AND COALESCE(kind,'')<>'archived' AND {} \
                 ORDER BY ts DESC, seq DESC LIMIT ?3",
                tracked_message!()
            ),
            params![from, to, limit as i64],
            |r| Ok((r.get::<_, String>(9)?, self.open_message(r)?)),
        )
    }

    pub(super) fn do_wait_cursors(&self, room: &str) -> Result<Vec<(String, i64)>> {
        self.rows(
            "SELECT name,wait_seq FROM members WHERE room=?1 ORDER BY name",
            params![room],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
    }

    pub(super) fn do_rewind_wake(&self, room: &str, member: &str, seq: i64) -> Result<()> {
        self.write(
            "UPDATE members SET wake_seq=MIN(wake_seq,?3) WHERE room=?1 AND name=?2",
            params![room, member, (seq - 1).max(0)],
        )
    }

    pub(super) fn do_last_wake_attempt(
        &self,
        recipient: &str,
        (room, seq): (&str, i64),
    ) -> Result<Option<i64>> {
        let ts: Option<i64> = self.optional(
            "SELECT MAX(ts) FROM delivery_attempts WHERE recipient=?1 AND outcome='tried' AND path IN ('watcher','channel') AND NOT (room=?2 AND seq=?3)",
            params![recipient, room, seq],
            |r| r.get(0),
        )?
        .flatten();
        Ok(ts)
    }

    pub(super) fn do_untold_attempts(
        &self,
        room: &str,
        member: &str,
    ) -> Result<Vec<(AttemptRow, String, i64)>> {
        self.rows(
            &format!(
                "SELECT {COLUMNS},m.sender,m.ts FROM delivery_attempts a JOIN messages m ON m.room=a.room AND m.seq=a.seq \
                 WHERE a.room=?1 AND a.told=0 AND ((m.sender=?2 AND a.attempt=4 AND a.outcome LIKE 'resolved:%') \
                 OR (a.recipient=?2 AND a.path='hook' AND a.outcome='tried')) ORDER BY a.seq,a.attempt"
            ),
            params![room, member],
            |r| Ok((from_row(r)?, r.get(8)?, r.get(9)?)),
        )
    }

    pub(super) fn do_open_tracked_from(&self, sender: &str, recipient: &str) -> Result<usize> {
        // a tracking is open while its newest attempt is a rung (1 to 3); the closing row is attempt 4
        let n: Option<i64> = self.optional(
            "SELECT COUNT(*) FROM (SELECT 1 FROM delivery_attempts a JOIN messages m ON m.room=a.room AND m.seq=a.seq \
             WHERE m.sender=?1 AND a.recipient=?2 GROUP BY a.room,a.seq HAVING MAX(a.attempt)<4)",
            params![sender, recipient],
            |r| r.get(0),
        )?;
        Ok(n.unwrap_or(0).max(0) as usize)
    }

    pub(super) fn do_prune_attempts(&self, before: i64) -> Result<usize> {
        // A tracking goes when its newest row is old. Only the trackings with an old row are looked at, found by age
        // through `delivery_attempts_ts` (#2973).
        self.immediate(|| {
            self.exec(
                "DELETE FROM delivery_attempts WHERE (room,seq,recipient) IN \
                 (SELECT o.room,o.seq,o.recipient FROM delivery_attempts o WHERE o.ts<?1 AND NOT EXISTS \
                  (SELECT 1 FROM delivery_attempts n WHERE n.room=o.room AND n.seq=o.seq AND n.recipient=o.recipient \
                   AND n.ts>=?1))",
                params![before],
            )
        })
    }

    pub(super) fn do_mark_attempt_told(&self, row: &AttemptRow) -> Result<()> {
        self.write(
            "UPDATE delivery_attempts SET told=1 WHERE room=?1 AND seq=?2 AND recipient=?3 AND attempt=?4",
            params![row.room, row.seq, row.recipient, row.attempt],
        )
    }
}

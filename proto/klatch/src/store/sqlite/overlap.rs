//! The `overlap:` notes (#3062): who tried a path a member claims, kept until that member's next turn. One row per
//! room, holder, claimer and claim (the holder's path and the time it was taken), so each is said once.

use super::{SqliteStore, be};
use crate::domain::{Result, names_a_path};
use rusqlite::{Connection, params};

/// The most notes one turn carries for a room; the rest follow on later turns.
const PER_TURN: i64 = 3;

/// The claim the note is about is still live.
const LIVE: &str =
    "EXISTS(SELECT 1 FROM claims c WHERE c.room=overlap_notes.room AND c.owner=overlap_notes.holder
     AND c.path=overlap_notes.path AND c.since=overlap_notes.since AND c.expires>?3)";

/// Version 61 to 62: the holders' private overlap notes (#3062).
pub(super) fn migrate_v61(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS overlap_notes(room TEXT NOT NULL, holder TEXT NOT NULL, claimer TEXT NOT NULL, path TEXT NOT NULL, since INTEGER NOT NULL, told INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(room, holder, claimer, path, since)) WITHOUT ROWID;",
    )
    .map_err(be)
}

impl SqliteStore {
    /// Keep a note that `claimer` tried the path `holder` claimed at `since`. A work item name (`ask:`, `ticket:`, a
    /// role and the like) is not a path and leaves none.
    pub(super) fn do_note_overlap(
        &self,
        (room, holder, claimer): (&str, &str, &str),
        (path, since): (&str, i64),
        now: i64,
    ) -> Result<()> {
        if holder == claimer || !names_a_path(path) {
            return Ok(());
        }
        // the holder's notes of claims that ended go with the next one, so the table stays small
        self.exec(
            &format!("DELETE FROM overlap_notes WHERE room=?1 AND holder=?2 AND NOT {LIVE}"),
            params![room, holder, now],
        )?;
        self.exec(
            "INSERT OR IGNORE INTO overlap_notes(room,holder,claimer,path,since) VALUES(?1,?2,?3,?4,?5)",
            params![room, holder, claimer, path, since],
        )?;
        Ok(())
    }

    /// The `(claimer, path)` notes `holder` has not been told, of claims still live; each is marked told.
    pub(super) fn do_take_overlaps(
        &self,
        room: &str,
        holder: &str,
        now: i64,
    ) -> Result<Vec<(String, String)>> {
        let due = || -> Result<Vec<(String, String, i64)>> {
            self.rows(
                &format!(
                    "SELECT claimer,path,since FROM overlap_notes WHERE room=?1 AND holder=?2 AND told=0 AND {LIVE}
                     ORDER BY path,claimer LIMIT {PER_TURN}"
                ),
                params![room, holder, now],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
        };
        // nothing to tell: no writer lock (#2383)
        self.record_when_due(
            || Ok(!due()?.is_empty()),
            || {
                let mut out = Vec::new();
                for (claimer, path, since) in due()? {
                    self.exec(
                        "UPDATE overlap_notes SET told=1 WHERE room=?1 AND holder=?2 AND claimer=?3 AND path=?4 AND since=?5",
                        params![room, holder, claimer, path, since],
                    )?;
                    out.push((claimer, path));
                }
                Ok(out)
            },
        )
    }
}

//! Whole-room deletion, member pruning and member removal.

use super::releases::Ended;
use super::*;

impl SqliteStore {
    pub(super) fn do_delete_rooms_with_prefix(
        &self,
        prefix: &str,
        _now: i64,
    ) -> Result<crate::store::DeletedRooms> {
        if prefix.is_empty() {
            return Ok(crate::store::DeletedRooms::default());
        }
        let n = prefix.chars().count() as i64;
        self.immediate(|| {
            let rooms: Vec<String> = self.rows(
                "SELECT DISTINCT room FROM members WHERE substr(room,1,?2)=?1
                 UNION SELECT DISTINCT room FROM messages WHERE substr(room,1,?2)=?1",
                params![prefix, n],
                |r| r.get(0),
            )?;
            let messages: i64 = self
                .conn
                .query_row(
                    "SELECT count(*) FROM messages WHERE substr(room,1,?2)=?1",
                    params![prefix, n],
                    |r| r.get(0),
                )
                .map_err(be)?;
            // every table that is keyed by a room, found from the schema so a table added later is not forgotten;
            // the record of refusals is an audit trail and stays
            let tables: Vec<String> = self.rows(
                "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'",
                params![],
                |r| r.get(0),
            )?;
            for t in tables.iter().filter(|t| t.as_str() != "refusals") {
                let has_room: bool = self
                    .rows(&format!("PRAGMA table_info(\"{t}\")"), params![], |r| {
                        r.get::<_, String>(1)
                    })?
                    .iter()
                    .any(|c| c == "room");
                if has_room {
                    self.exec(
                        &format!("DELETE FROM \"{t}\" WHERE substr(room,1,?2)=?1"),
                        params![prefix, n],
                    )?;
                }
            }
            // a room's policy keys: its label, and its grantor and room grants (#893)
            for key_prefix in ["label:", "grantor:", "room-clear:"] {
                let head = format!("{key_prefix}{prefix}");
                let n = head.chars().count() as i64;
                self.exec(
                    "DELETE FROM policy WHERE substr(key,1,?2)=?1",
                    params![head, n],
                )?;
            }
            Ok(crate::store::DeletedRooms {
                rooms: rooms.len(),
                messages: messages as usize,
            })
        })
    }

    pub(super) fn do_prune_members(&self, older_than: i64, now: i64) -> Result<usize> {
        self.immediate(|| {
            let cutoff = now - older_than;
            // A member that may return (it holds a live claim) keeps its rows, so a session resumed after days
            // finds its read cursor; later sources of "may return" (parked, open task) join this list.
            let keep = self.members_that_may_return(now)?;
            let kept = |name: &str| keep.iter().any(|k| k == name);
            self.prune_sessions(cutoff, &kept)?;
            // the lapse record is otherwise pruned only by a claim sweep: a store with no claim attempts kept its rows
            // past the report window (#1620)
            self.prune_lapses_past_window(now)?;
            let (removed, names) = self.prune_member_rows(cutoff, &kept)?;
            for name in names {
                self.forget_departed(&name)?;
            }
            Ok(removed)
        })
    }

    /// Delete the sessions not seen since `cutoff` whose member is not spared.
    fn prune_sessions(&self, cutoff: i64, kept: &dyn Fn(&str) -> bool) -> Result<()> {
        let old_sessions: Vec<(String, String)> = self.rows(
            "SELECT session_id,member FROM sessions WHERE ts<?1",
            params![cutoff],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        for (id, _) in old_sessions.iter().filter(|(_, m)| !kept(m)) {
            self.exec("DELETE FROM sessions WHERE session_id=?1", params![id])?;
        }
        Ok(())
    }

    /// Delete the room memberships not seen since `cutoff` whose member is not spared: how many rows went, and
    /// the names that lost one. A seat never seen (last-seen 0, #2326) counts from when it was joined, and a seat in a
    /// direct-message room stays while it has unread mail no older than the cutoff, or the recipient would lose it.
    fn prune_member_rows(
        &self,
        cutoff: i64,
        kept: &dyn Fn(&str) -> bool,
    ) -> Result<(usize, Vec<String>)> {
        let old: Vec<(String, String)> = self.rows(
            "SELECT room,name FROM members m
                 WHERE CASE WHEN last_seen>0 THEN last_seen ELSE joined END<?1
                 AND NOT (EXISTS (SELECT 1 FROM policy p WHERE p.key='dm:'||m.room)
                     AND EXISTS (SELECT 1 FROM messages x WHERE x.room=m.room AND x.sender<>m.name
                         AND x.seq>m.last_seq AND x.ts>=?1))",
            params![cutoff],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let mut names: Vec<String> = Vec::new();
        let mut removed = 0;
        for (room, name) in old.iter().filter(|(_, n)| !kept(n)) {
            removed += self.exec(
                "DELETE FROM members WHERE room=?1 AND name=?2",
                params![room, name],
            )?;
            if !names.contains(name) {
                names.push(name.clone());
            }
        }
        Ok((removed, names))
    }

    /// A name that no longer belongs to any room takes its per-member rows with it.
    fn forget_departed(&self, name: &str) -> Result<()> {
        let still: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM members WHERE name=?1",
                params![name],
                |r| r.get(0),
            )
            .map_err(be)?;
        if still > 0 {
            return Ok(());
        }
        for sql in [
            "DELETE FROM claims_seen WHERE member=?1",
            "DELETE FROM asks_reported WHERE member=?1",
            "DELETE FROM asks_escalated WHERE member=?1",
            "DELETE FROM hook_runs WHERE member=?1",
            "DELETE FROM member_mode WHERE member=?1",
            "DELETE FROM claim_waits WHERE member=?1",
            "DELETE FROM overlap_notes WHERE holder=?1",
            "DELETE FROM member_parked WHERE member=?1",
            "DELETE FROM member_trail WHERE member=?1",
            "DELETE FROM machine_checkpoints WHERE member=?1",
            "DELETE FROM ask_routes WHERE member=?1",
            // a reused name must not inherit the old parent, scope, attributes or delivery records (#2378)
            "DELETE FROM member_parent WHERE member=?1",
            "DELETE FROM member_scope WHERE member=?1",
            "DELETE FROM member_attrs WHERE member=?1",
            "DELETE FROM read_shown WHERE member=?1",
            "DELETE FROM asks_lapse_reported WHERE member=?1",
        ] {
            self.exec(sql, params![name])?;
        }
        Ok(())
    }

    pub(super) fn do_remove_member(&self, room: &str, member: &str, now: i64) -> Result<usize> {
        self.immediate(|| {
            let held: Vec<(String, i64, i64)> = self.rows(
                "SELECT path,expires,since FROM claims WHERE room=?1 AND owner=?2",
                params![room, member],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?;
            let released = held.iter().filter(|(_, expires, _)| *expires > now).count();
            for (path, expires, since) in &held {
                self.record_ended(Ended::at(room, path, (*since, *expires), now), "removed");
            }
            for sql in [
                "DELETE FROM claims WHERE room=?1 AND owner=?2",
                // a member that is gone is not stuck: its lapse is not reported after it was removed (#1620)
                "DELETE FROM claim_lapses WHERE room=?1 AND owner=?2",
                "DELETE FROM members WHERE room=?1 AND name=?2",
                "DELETE FROM machine_checkpoints WHERE room=?1 AND member=?2",
                // room-keyed rows of a removed member (#2378); the per-member rows stay, the name may be in other rooms
                "DELETE FROM read_shown WHERE room=?1 AND member=?2",
                "DELETE FROM asks_lapse_reported WHERE room=?1 AND member=?2",
            ] {
                self.exec(sql, params![room, member])?;
            }
            Ok(released)
        })
    }
}

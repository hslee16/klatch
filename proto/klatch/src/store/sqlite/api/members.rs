//! The SQLite side of the `MemberStore` area.

use super::super::machine_checkpoint::{CheckpointWrite, StatusWrite};
use super::super::{SqliteStore, be};
use crate::domain::delivery::AttemptRow;
use crate::domain::{Gap, gap, marks_time};
use crate::domain::{HookRun, MemberAttrs, MemberInfo, Parked, Result};
use crate::domain::{Message, ReleaseOutcome, SeatClaim, SeatOutcome, SeatRecord, SpawnOutcome};
use crate::store::MemberStore;
use crate::store::NoteKind;
use crate::store::{HookEvent, Seat};
use rusqlite::params;

impl MemberStore for SqliteStore {
    fn record_attempt(&self, row: &AttemptRow) -> Result<bool> {
        self.do_record_attempt(row)
    }

    fn attempts_of(&self, room: &str, seq: i64, recipient: &str) -> Result<Vec<AttemptRow>> {
        self.do_attempts_of(room, seq, recipient)
    }

    fn tracking_candidates(
        &self,
        from: i64,
        to: i64,
        limit: usize,
    ) -> Result<Vec<(String, Message)>> {
        self.do_tracking_candidates((from, to), limit)
    }

    fn wait_cursors(&self, room: &str) -> Result<Vec<(String, i64)>> {
        self.do_wait_cursors(room)
    }

    fn rewind_wake(&self, room: &str, member: &str, seq: i64) -> Result<()> {
        self.do_rewind_wake(room, member, seq)
    }

    fn last_wake_attempt(&self, recipient: &str, except: (&str, i64)) -> Result<Option<i64>> {
        self.do_last_wake_attempt(recipient, except)
    }

    fn untold_attempts(&self, room: &str, member: &str) -> Result<Vec<(AttemptRow, String, i64)>> {
        self.do_untold_attempts(room, member)
    }

    fn open_tracked_from(&self, sender: &str, recipient: &str) -> Result<usize> {
        self.do_open_tracked_from(sender, recipient)
    }

    fn prune_attempts(&self, before: i64) -> Result<usize> {
        self.do_prune_attempts(before)
    }

    fn mark_attempt_told(&self, row: &AttemptRow) -> Result<()> {
        self.do_mark_attempt_told(row)
    }

    fn seat_record(&self, name: &str) -> Result<Option<SeatRecord>> {
        self.do_seat(name)
    }

    fn claim_seat(&self, claim: &SeatClaim, now: i64) -> Result<SeatOutcome> {
        self.do_claim_seat(claim, now)
    }

    fn seat_superseded_by(
        &self,
        name: &str,
        session: &str,
        now: i64,
    ) -> Result<Option<SeatRecord>> {
        self.do_seat_superseded_by(name, session, now)
    }

    fn release_seat(&self, name: &str, session: &str, now: i64) -> Result<bool> {
        self.do_release_seat(name, session, now)
    }

    fn spawn_seat(&self, name: &str, parent: &str, now: i64) -> Result<SpawnOutcome> {
        self.do_spawn_seat(name, parent, now)
    }

    fn release_dynamic_seat(&self, name: &str, parent: &str, now: i64) -> Result<ReleaseOutcome> {
        self.do_release_dynamic_seat(name, parent, now)
    }

    fn release_children_of(&self, parent: &str, now: i64) -> Result<usize> {
        self.do_release_children_of(parent, now)
    }

    fn take_seat_forwards(&self, parent: &str) -> Result<Vec<(String, i64)>> {
        self.do_take_seat_forwards(parent)
    }

    fn note_session(&self, session_id: &str, member: &str, now: i64) -> Result<()> {
        #[cfg(test)]
        {
            // taken in its own statement, so the borrow has ended when the hook runs
            let hook = self.before_note_session.borrow_mut().take();
            if let Some(hook) = hook {
                hook();
            }
        }
        self.write(
            "INSERT INTO sessions(session_id,member,ts) VALUES(?1,?2,?3)
             ON CONFLICT(session_id) DO UPDATE SET member=?2, ts=?3",
            params![session_id, member, now],
        )
    }

    fn session_of_member(&self, member: &str) -> Result<Option<String>> {
        self.optional(
            "SELECT session_id FROM sessions WHERE member=?1 ORDER BY ts DESC LIMIT 1",
            params![member],
            |r| r.get(0),
        )
    }

    fn member_of_session(&self, session_id: &str) -> Result<Option<String>> {
        self.optional(
            "SELECT member FROM sessions WHERE session_id=?1",
            params![session_id],
            |r| r.get(0),
        )
    }

    fn prune_members(&self, older_than: i64, now: i64) -> Result<usize> {
        self.do_prune_members(older_than, now)
    }

    fn member_scope(&self, member: &str) -> Result<Option<String>> {
        self.optional(
            "SELECT scope FROM member_scope WHERE member=?1",
            params![member],
            |r| r.get(0),
        )
    }

    fn set_member_scope(&self, member: &str, scope: &str, now: i64) -> Result<()> {
        self.write(
            "INSERT INTO member_scope(member,scope,ts) VALUES(?1,?2,?3)
             ON CONFLICT(member) DO UPDATE SET scope=?2, ts=?3",
            params![member, scope, now],
        )
    }

    fn set_member_scope_if_absent(&self, member: &str, scope: &str, now: i64) -> Result<()> {
        self.write(
            "INSERT INTO member_scope(member,scope,ts) VALUES(?1,?2,?3)
             ON CONFLICT(member) DO NOTHING",
            params![member, scope, now],
        )
    }

    fn member_attrs(&self, member: &str) -> Result<Option<MemberAttrs>> {
        self.optional(
            "SELECT member_id,repository,directory FROM member_attrs WHERE member=?1",
            params![member],
            |r| {
                Ok(MemberAttrs::new(
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            },
        )
    }

    fn note_member_attrs(&self, member: &str, attrs: &MemberAttrs, now: i64) -> Result<()> {
        self.write(
            "INSERT INTO member_attrs(member,member_id,repository,directory,ts) VALUES(?1,?2,?3,?4,?5)
             ON CONFLICT(member) DO UPDATE SET repository=?3, directory=?4, ts=?5",
            params![member, attrs.member_id, attrs.repository, attrs.directory, now],
        )
    }

    fn members_in_repository(&self, repository: &str) -> Result<Vec<String>> {
        if repository.is_empty() {
            return Ok(Vec::new());
        }
        self.rows(
            "SELECT member FROM member_attrs WHERE repository=?1 ORDER BY member",
            params![repository],
            |r| r.get(0),
        )
    }

    fn note_due(&self, at: Seat, kind: NoteKind, fp: i64, force: bool) -> Result<bool> {
        // the column names are fixed here, never taken from a caller
        let (read, write) = match kind {
            NoteKind::Asks => (
                "SELECT notes_fp FROM members WHERE room=?1 AND name=?2",
                "UPDATE members SET notes_fp=?3 WHERE room=?1 AND name=?2",
            ),
            NoteKind::Refused => (
                "SELECT refused_fp FROM members WHERE room=?1 AND name=?2",
                "UPDATE members SET refused_fp=?3 WHERE room=?1 AND name=?2",
            ),
        };
        let last: Option<i64> =
            self.optional(read, params![at.room, at.member], |r| r.get::<_, i64>(0))?;
        let Some(last) = last else {
            // not a member row: nothing is remembered, so nothing can repeat
            return Ok(fp != 0);
        };
        if last != fp {
            self.exec(write, params![at.room, at.member, fp])?;
        }
        Ok(fp != 0 && (force || last != fp))
    }

    fn set_status(&self, at: Seat, status: &str, now: i64) -> Result<()> {
        self.immediate(|| {
            self.touch(at.room, at.member, now)?;
            self.exec(
                "UPDATE members SET status=?3, status_ts=?4,
                        done_ts=CASE WHEN ?3 LIKE 'done%' THEN ?4 ELSE done_ts END
                 WHERE room=?1 AND name=?2",
                params![at.room, at.member, status, now],
            )
            .map(|_| ())
        })
    }

    fn clear_done(&self, at: Seat, _now: i64) -> Result<()> {
        // no `touch`: this runs on a post or claim that already refreshed presence, and a member that is not in
        // the room has no status to clear
        self.exec(
            "UPDATE members SET status=NULL, status_ts=0 WHERE room=?1 AND name=?2 AND status LIKE 'done%'",
            params![at.room, at.member],
        )
        .map(|_| ())
    }

    fn record_hook_run(&self, run: &HookEvent, now: i64) -> Result<()> {
        let HookEvent {
            member,
            event,
            bytes,
        } = *run;
        // a session start begins the member's count of bytes injected since it again; the totals stay
        self.immediate(|| {
            if event == "SessionStart" {
                self.exec(
                    "UPDATE hook_runs SET since_start=0 WHERE member=?1",
                    params![member],
                )?;
            }
            // the time since the member's latest event goes to the row of the one that ends it (#3071)
            let (mut in_turn, mut between) = (0, 0);
            let marks = marks_time(event);
            if marks {
                let before: Vec<(String, i64)> = self.rows(
                    "SELECT event,last_ts FROM hook_runs WHERE member=?1 AND latest=1",
                    params![member],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )?;
                if let Some((before, at)) = before.first() {
                    let secs = (now - at).max(0);
                    match gap(before, event) {
                        Some(Gap::InTurn) => in_turn = secs,
                        Some(Gap::BetweenTurns) => between = secs,
                        None => {}
                    }
                }
                self.exec(
                    "UPDATE hook_runs SET latest=0 WHERE member=?1",
                    params![member],
                )?;
            }
            self.exec(
                "INSERT INTO hook_runs(member,event,last_ts,runs,last_bytes,total_bytes,max_bytes,since_start) VALUES(?1,?2,?3,1,?4,?4,?4,?4)
                 ON CONFLICT(member,event) DO UPDATE SET last_ts=?3, runs=runs+1, last_bytes=?4,
                   total_bytes=total_bytes+?4, max_bytes=MAX(max_bytes,?4), since_start=since_start+?4",
                params![member, event, now, bytes],
            )?;
            self.exec(
                "UPDATE hook_runs SET in_turn_secs=in_turn_secs+?3, between_secs=between_secs+?4, latest=?5 WHERE member=?1 AND event=?2",
                params![member, event, in_turn, between, marks],
            )
            .map(|_| ())
        })
    }

    fn hook_runs(&self, member: &str) -> Result<Vec<HookRun>> {
        self.rows(
            "SELECT event,last_ts,runs,last_bytes,total_bytes,max_bytes,since_start,in_turn_secs,between_secs FROM hook_runs WHERE member=?1 ORDER BY event",
            params![member],
            |r| {
                Ok(HookRun {
                    event: r.get(0)?,
                    last_ts: r.get(1)?,
                    runs: r.get(2)?,
                    last_bytes: r.get(3)?,
                    total_bytes: r.get(4)?,
                    max_bytes: r.get(5)?,
                    since_start: r.get(6)?,
                    in_turn_secs: r.get(7)?,
                    between_secs: r.get(8)?,
                })
            },
        )
    }

    fn note_member_mode(&self, member: &str, mode: &str, now: i64) -> Result<()> {
        self.write(
            "INSERT INTO member_mode(member,mode,ts) VALUES(?1,?2,?3)
             ON CONFLICT(member) DO UPDATE SET mode=?2, ts=?3",
            params![member, mode, now],
        )
    }

    fn member_modes(&self) -> Result<Vec<(String, String, i64)>> {
        self.rows(
            "SELECT member,mode,ts FROM member_mode ORDER BY member",
            params![],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
    }

    fn trail_of(&self, member: &str) -> Result<crate::domain::Trail> {
        self.do_trail_of(member)
    }

    fn save_trail(&self, member: &str, trail: &crate::domain::Trail, now: i64) -> Result<()> {
        self.do_save_trail(member, trail, now)
    }

    fn clear_trail(&self, member: &str) -> Result<()> {
        self.do_clear_trail(member)
    }

    fn put_machine_checkpoint(
        &self,
        at: (&str, &str),
        body: &str,
        last: bool,
        now: i64,
    ) -> Result<bool> {
        let (room, member) = at;
        let cp = CheckpointWrite {
            room,
            member,
            body,
            last,
        };
        self.do_put_machine_checkpoint(&cp, now)
    }

    fn put_machine_status(
        &self,
        at: Seat,
        status: (&str, &str),
        owned: &[&str],
        when: (i64, i64),
    ) -> Result<bool> {
        let (text, class) = status;
        self.do_put_machine_status(at, &StatusWrite { text, class, owned }, when)
    }

    fn machine_checkpoints(&self, room: &str) -> Result<Vec<crate::domain::MachineCheckpoint>> {
        self.do_machine_checkpoints(room)
    }

    fn members(&self, room: &str) -> Result<Vec<MemberInfo>> {
        self.rows(
            "SELECT m.name,m.last_seen,m.status,NULLIF(p.parent,''),k.why,k.back_by,m.joined,m.status_ts FROM members m
             LEFT JOIN member_parent p ON p.member=m.name
             LEFT JOIN member_parked k ON k.member=m.name WHERE m.room=?1 ORDER BY m.name",
            params![room],
            |r| {
                let why: Option<String> = r.get(4)?;
                let back_by: Option<i64> = r.get(5)?;
                Ok(MemberInfo {
                    status_ts: r.get::<_, Option<i64>>(7)?.unwrap_or(0),
                    name: r.get(0)?,
                    joined: r.get::<_, Option<i64>>(6)?.unwrap_or(0),
                    last_seen: r.get(1)?,
                    status: r.get(2)?,
                    parent: r.get(3)?,
                    parked: back_by.map(|back_by| Parked {
                        why: why.unwrap_or_default(),
                        back_by,
                    }),
                    kind: None,
                    place: None,
                    mode: None,
                    advisory: false,
                    evidence: Default::default(), harness_shown: None, declared_harness: None, seat: None,
                })
            },
        )
    }

    fn park(&self, member: &str, parked: &Parked, now: i64) -> Result<()> {
        self.do_park(member, parked, now)
    }

    fn park_of(&self, member: &str) -> Result<Option<Parked>> {
        self.do_park_of(member)
    }

    fn unpark(&self, member: &str, now: i64) -> Result<()> {
        self.do_unpark(member, now)
    }

    fn note_parent(&self, member: &str, parent: &str, now: i64) -> Result<()> {
        self.write(
            "INSERT OR IGNORE INTO member_parent(member,parent,ts) VALUES(?1,?2,?3)",
            params![member, parent, now],
        )
    }

    fn parent_of(&self, member: &str) -> Result<Option<String>> {
        self.optional(
            "SELECT parent FROM member_parent WHERE member=?1",
            params![member],
            |r| r.get(0),
        )
    }

    fn set_muted(&self, at: Seat, muted: bool, now: i64) -> Result<()> {
        self.update_member(
            (at.room, at.member, now),
            "UPDATE members SET muted=?3 WHERE room=?1 AND name=?2",
            &i64::from(muted),
        )
    }

    fn member_cursors(&self, room: &str) -> Result<Vec<crate::domain::MemberCursor>> {
        self.rows(
            "SELECT name,COALESCE(last_seq,0),hook_seq,MAX(wait_seq,wake_seq),muted FROM members WHERE room=?1 ORDER BY name",
            params![room],
            |r| {
                Ok(crate::domain::MemberCursor {
                    name: r.get(0)?,
                    read: r.get(1)?,
                    hook: r.get(2)?,
                    polled: r.get(3)?,
                    muted: r.get::<_, i64>(4)? != 0,
                })
            },
        )
    }

    fn own_post_count(&self, room: &str, member: &str) -> Result<i64> {
        self.conn
            .query_row(
                "SELECT COUNT(*) FROM messages WHERE room=?1 AND sender=?2 AND COALESCE(kind,'')<>'archived'",
                params![room, member],
                |r| r.get(0),
            )
            .map_err(be)
    }

    fn is_muted(&self, at: Seat) -> Result<bool> {
        let muted = self.optional(
            "SELECT muted FROM members WHERE room=?1 AND name=?2",
            params![at.room, at.member],
            |r| r.get::<_, i64>(0),
        )?;
        Ok(muted.is_some_and(|m| m != 0))
    }

    fn block_member(&self, room: &str, member: &str, now: i64) -> Result<()> {
        self.conn
            .execute(
                "INSERT OR REPLACE INTO member_blocks(room,member,ts) VALUES(?1,?2,?3)",
                params![room, member, now],
            )
            .map(|_| ())
            .map_err(be)
    }

    fn unblock_member(&self, room: &str, member: &str) -> Result<bool> {
        let n = self.exec(
            "DELETE FROM member_blocks WHERE room=?1 AND member=?2",
            params![room, member],
        )?;
        Ok(n > 0)
    }

    fn is_blocked(&self, room: &str, member: &str) -> Result<bool> {
        let n: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM member_blocks WHERE member=?2 AND (room=?1 OR room='*')",
                params![room, member],
                |r| r.get(0),
            )
            .map_err(be)?;
        Ok(n > 0)
    }

    fn remove_member(&self, room: &str, member: &str, now: i64) -> Result<usize> {
        self.do_remove_member(room, member, now)
    }

    fn rooms_in(&self, member: &str) -> Result<Vec<String>> {
        self.do_rooms_in(member)
    }

    fn ask_exits_due(&self, member: &str) -> Result<Vec<String>> {
        self.do_ask_exits_due(member)
    }

    fn ask_room_members(&self, room: &str) -> Result<Vec<String>> {
        self.do_ask_room_members(room)
    }

    fn ask_exits_of(&self, room: &str) -> Result<Vec<String>> {
        self.do_ask_exits_of(room)
    }

    fn await_ask_exit(&self, room: &str, member: &str) -> Result<()> {
        self.do_await_ask_exit(room, member)
    }

    fn leave_ask_room(&self, room: &str, member: &str, head: i64, now: i64) -> Result<()> {
        self.do_leave_ask_room(room, member, head, now)
    }

    fn drop_ask_exit(&self, room: &str, member: &str) -> Result<()> {
        self.do_drop_ask_exit(room, member)
    }

    fn rooms_with_seq(&self, seq: i64) -> Result<Vec<String>> {
        self.do_rooms_with_seq(seq)
    }

    fn rooms_of(&self, member: &str) -> Result<Vec<String>> {
        self.rows(
            "SELECT room FROM members WHERE name=?1 ORDER BY room",
            params![member],
            |r| r.get(0),
        )
    }
}

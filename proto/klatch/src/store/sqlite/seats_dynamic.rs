//! Dynamic seats (#2771): spawn, release by the parent, release when the parent ends, and the forwarded line. The rules
//! are `domain::seat_dynamic`; every step runs in one write transaction and keeps an audit row from stored fields only.

use super::SqliteStore;
use crate::domain::{
    KIND_DYNAMIC, POLICY_SAME_USER, ReleaseOutcome, Result, SpawnOutcome, release_rule, spawn_rule,
};
use crate::store::{ClaimStore, MemberStore, NewAudit, NewRefusal, PolicyStore};
use rusqlite::params;

impl SqliteStore {
    pub(super) fn do_spawn_seat(&self, name: &str, parent: &str, now: i64) -> Result<SpawnOutcome> {
        self.immediate(|| {
            let existing = self.do_seat(name)?;
            let member = self
                .optional(
                    "SELECT 1 FROM members WHERE name=?1 LIMIT 1",
                    params![name],
                    |r| r.get::<_, i64>(0),
                )?
                .is_some();
            let live: i64 = self
                .optional(
                    "SELECT COUNT(*) FROM seats WHERE parent=?1 AND kind=?2 AND released=0",
                    params![parent, KIND_DYNAMIC],
                    |r| r.get(0),
                )?
                .unwrap_or(0);
            if let Some(rule) = spawn_rule(existing.as_ref(), member, live) {
                let detail = format!("spawner={parent} rule={rule}");
                self.record_audit(&NewAudit::new("seat-refused", name, &detail), now)?;
                self.record_refusal(&NewRefusal::new(name, "", "seat-spawn", rule), now)?;
                return Ok(SpawnOutcome::Refused(rule));
            }
            self.exec(
                "INSERT INTO seats(name,kind,holder_session,epoch,takeover_policy,parent,created,seen) VALUES(?1,?2,'',0,?3,?4,?5,0)",
                params![name, KIND_DYNAMIC, POLICY_SAME_USER, parent, now],
            )?;
            let detail = format!("parent={parent} kind={KIND_DYNAMIC}");
            self.record_audit(&NewAudit::new("seat-spawn", name, &detail), now)?;
            Ok(SpawnOutcome::Spawned)
        })
    }

    /// The messages of others that `name` has not read, over every room it has joined.
    fn unread_everywhere(&self, name: &str) -> Result<i64> {
        let mut unread = 0;
        for room in self.rooms_of(name)? {
            unread += self.unread_after(&room, name)?.0.len() as i64;
        }
        Ok(unread)
    }

    /// Close a dynamic seat: no holder, the child's claims released, the time of the release kept.
    fn close_dynamic(&self, name: &str, forward: i64, now: i64) -> Result<()> {
        self.release_member_claims(name, now)?;
        self.exec(
            "UPDATE seats SET holder_session='', released=?2, forward=?3 WHERE name=?1",
            params![name, now, forward],
        )?;
        Ok(())
    }

    pub(super) fn do_release_dynamic_seat(
        &self,
        name: &str,
        parent: &str,
        now: i64,
    ) -> Result<ReleaseOutcome> {
        self.immediate(|| {
            let seat = self.do_seat(name)?;
            if let Some(rule) = release_rule(seat.as_ref(), parent) {
                let detail = format!("releaser={parent} rule={rule}");
                self.record_audit(&NewAudit::new("seat-refused", name, &detail), now)?;
                self.record_refusal(&NewRefusal::new(name, "", "seat-release", rule), now)?;
                return Ok(ReleaseOutcome::Refused(rule));
            }
            let unread = self.unread_everywhere(name)?;
            self.close_dynamic(name, if unread > 0 { unread } else { -1 }, now)?;
            let detail = format!("parent={parent} unread={unread}");
            self.record_audit(&NewAudit::new("seat-release", name, &detail), now)?;
            Ok(ReleaseOutcome::Released { unread })
        })
    }

    pub(super) fn do_release_children_of(&self, parent: &str, now: i64) -> Result<usize> {
        self.immediate(|| {
            let kids: Vec<String> = self.rows(
                "SELECT name FROM seats WHERE parent=?1 AND kind=?2 AND released=0 ORDER BY name",
                params![parent, KIND_DYNAMIC],
                |r| r.get(0),
            )?;
            for name in &kids {
                self.close_dynamic(name, -1, now)?;
                let detail = format!("parent={parent} cause=parent-ended");
                self.record_audit(&NewAudit::new("seat-release", name, &detail), now)?;
            }
            Ok(kids.len())
        })
    }

    pub(super) fn do_take_seat_forwards(&self, parent: &str) -> Result<Vec<(String, i64)>> {
        self.immediate(|| {
            let told: Vec<(String, i64)> = self.rows(
                "SELECT name,forward FROM seats WHERE parent=?1 AND kind=?2 AND forward>0 ORDER BY released,name",
                params![parent, KIND_DYNAMIC],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            if !told.is_empty() {
                self.exec(
                    "UPDATE seats SET forward=-1 WHERE parent=?1 AND kind=?2 AND forward>0",
                    params![parent, KIND_DYNAMIC],
                )?;
            }
            Ok(told)
        })
    }
}

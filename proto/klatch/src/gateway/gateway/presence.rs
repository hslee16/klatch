//! Who a session is and when it was last seen: parks, hook runs, notes about the member and its scope.

use super::*;

impl<S: Store> Gateway<S> {
    /// A `parked:` post parks its sender; any other post is a sign of life and ends a park (DESIGN section 32 item
    /// 45). The post already happened, so a failure here is not the post's failure.
    pub(super) fn park_by_post(&self, who: &Principal, body: &str) {
        let now = self.now();
        let _ = match parse_parked(body, now) {
            Some(p) => self.store.park(&who.member, &p, now),
            None => self.store.unpark(&who.member, now),
        };
    }

    /// The Stop hook at the end of a turn: the turn was a sign of life, and background tasks or crons still
    /// running mean the member now waits on them (parked until it next speaks or the default horizon passes).
    pub fn record_stop(
        &self,
        who: &Principal,
        background_tasks: usize,
        crons: usize,
    ) -> Result<()> {
        check_member(who)?;
        self.check_own_record_live(who)?;
        let now = self.now();
        if self.declared_park(&who.member, now)? {
            return Ok(());
        }
        self.store.unpark(&who.member, now)?;
        match Parked::from_stop(background_tasks, crons, now) {
            Some(parked) => self.store.park(&who.member, &parked, now),
            None => Ok(()),
        }
    }

    /// Any hook that runs is a sign of life: it ends a park.
    pub fn sign_of_life(&self, who: &Principal) -> Result<()> {
        check_member(who)?;
        self.check_own_record_live_and_renew(who)?;
        let now = self.now();
        if self.declared_park(&who.member, now)? {
            return Ok(());
        }
        self.store.unpark(&who.member, now)
    }

    /// A park the member declared still holds: the hooks of the turn that declared it must not end it (#3377). A new
    /// prompt, a session start or a post that is not `parked:` does.
    fn declared_park(&self, member: &str, now: i64) -> Result<bool> {
        let parked = self.store.park_of(member)?;
        Ok(parked.is_some_and(|p| p.holds(now) && p.declared()))
    }

    /// Remember that the caller is a child of `parent`, the member whose session started the caller's (#24); `None`
    /// records that a parent was looked for and there is none, so it is not looked for again. The first answer noted
    /// is kept.
    pub fn note_parent(&self, who: &Principal, parent: Option<&str>) -> Result<()> {
        check_member(who)?;
        self.check_own_record_live(who)?;
        let parent = parent.unwrap_or("");
        let acceptable = parent.is_empty() || (valid_name(parent) && parent != who.member);
        invalid(acceptable, "bad parent member".into())?;
        self.store.note_parent(&who.member, parent, self.now())
    }

    /// The rooms the caller has joined, without reading anything: a hook that only needs to act on each room (a
    /// session ending) must not use up the messages a digest would show the member's next session.
    pub fn rooms(&self, who: &Principal) -> Result<Vec<String>> {
        check_member(who)?;
        self.check_own_record_live(who)?;
        self.store.rooms_in(&who.member)
    }

    /// Set the caller's own status in a room (for example `done`). Short, one line, no control characters. A status is
    /// stored on a member row, so on a name no one has used this makes the room and needs what making it needs (#2339).
    pub fn set_status(&self, who: &Principal, room: &str, status: &str) -> Result<()> {
        check_member(who)?;
        check_room(room)?;
        check_status(status)?;
        let op = Operation::Status {
            room: room.into(),
            status: status.into(),
        };
        let may_pause = || self.may_write(who, &op);
        self.refuse_text(who, (room, "status"), (status, &may_pause))?;
        self.authorize(who, &op)?;
        self.check_seat(who, (room, "status"))?;
        let created = self.check_creation(who, room)?;
        self.write_noting_creation((who, room), created, || {
            self.store
                .set_status(Seat::new(room, &who.member), status.trim(), self.now())
        })
    }

    /// Record that one of the caller's hook events ran, and how many bytes it printed (never the content).
    pub fn record_hook_run(&self, who: &Principal, event: &str, bytes: usize) -> Result<()> {
        check_member(who)?;
        check_event_name(event)?;
        // the end of a session may record itself after its credential idled out; no other event may (#835), and not
        // once another credential took its place (#2344)
        if event == "SessionEnd" {
            self.check_not_replaced(who)?;
        } else {
            // every other hook event proves the session is alive, so it renews the credential (#1027)
            self.check_own_record_live_and_renew(who)?;
        }
        // the member was woken: whatever it waited for, it is here (#3377)
        if matches!(event, "SessionStart" | "UserPromptSubmit") {
            self.store.unpark(&who.member, self.now())?;
        }
        self.store.record_hook_run(
            &HookEvent::new(&who.member, event, bytes as i64),
            self.now(),
        )
    }

    /// The latest run of each hook event recorded for `member`: the caller's own freely, anyone else's through the guard.
    pub fn hook_runs(&self, who: &Principal, member: &str) -> Result<Vec<crate::domain::HookRun>> {
        check_member(who)?;
        if !valid_name(member) {
            return Err(Error::Invalid("bad member name".into()));
        }
        // a member reads its own record freely; another member's goes through the guard (#161)
        if member != who.member {
            self.check_guard(who, &Operation::admin("hook_runs", member))?;
        }
        self.store.hook_runs(member)
    }

    /// Remember the permission mode the caller's session reported (#553). A mode is a short word, so anything else
    /// is refused rather than stored.
    pub fn note_member_mode(&self, who: &Principal, mode: &str) -> Result<()> {
        check_member(who)?;
        self.check_own_record_live(who)?;
        invalid(identifier(mode, 40, ""), "bad permission mode".into())?;
        self.store.note_member_mode(&who.member, mode, self.now())
    }

    /// Remember that the caller is the member of harness session `session_id`.
    pub fn note_session(&self, who: &Principal, session_id: &str) -> Result<()> {
        check_member(who)?;
        self.check_own_record_live(who)?;
        check_session_id(session_id)?;
        self.store.note_session(session_id, &who.member, self.now())
    }

    /// `note_session` for a harness session whose id the caller declares itself (Pi and omp, #3185): refused when another
    /// member already holds the id, so naming a session cannot take it over from the member that has it.
    pub fn bind_session(&self, who: &Principal, session_id: &str) -> Result<()> {
        check_member(who)?;
        self.check_own_record_live(who)?;
        check_session_id(session_id)?;
        if self
            .store
            .member_of_session(session_id)?
            .is_some_and(|held| held != who.member)
        {
            return Err(Error::Invalid(
                "that session id is already noted for another member".into(),
            ));
        }
        self.store.note_session(session_id, &who.member, self.now())
    }

    /// Housekeeping at session start: remove members not seen for `older_than` seconds. Returns how many.
    pub fn prune_members(&self, who: &Principal, older_than: i64) -> Result<usize> {
        check_member(who)?;
        self.check_guard(who, &Operation::admin("prune", &older_than.to_string()))?;
        self.store.prune_members(older_than, self.now())
    }

    /// Declare the scope the caller works in (a repository, a bot's area, a project): claims then conflict only
    /// inside one scope (DESIGN section 27).
    pub fn set_scope(&self, who: &Principal, scope: &str) -> Result<()> {
        check_member(who)?;
        self.check_own_record_live(who)?;
        self.refuse_facilitator(who, "scope")?;
        if !crate::domain::valid_scope(scope) {
            return Err(Error::Invalid(
                "bad scope: 1 to 80 characters of letters, digits and . : _ - /".into(),
            ));
        }
        self.store.set_member_scope(&who.member, scope, self.now())
    }

    /// The scope the caller declared or was given, if any.
    pub fn scope_of(&self, who: &Principal) -> Result<Option<String>> {
        check_member(who)?;
        self.check_own_record_live(who)?;
        self.store.member_scope(&who.member)
    }
}

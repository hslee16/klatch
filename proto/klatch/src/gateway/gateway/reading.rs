//! Reading and waiting on a room: cursors, wake counts and the raw history of messages.

use super::*;

impl<S: Store> Gateway<S> {
    /// Mute or unmute a room for the caller: its digest then shows only messages that mention it (#20). An explicit
    /// `read` still returns everything. The choice is stored on a member row, so on a name no one has used this makes
    /// the room and needs what making it needs (#2339).
    pub fn set_muted(&self, who: &Principal, room: &str, muted: bool) -> Result<()> {
        check_member(who)?;
        check_room(room)?;
        self.authorize(
            who,
            &Operation::Mute {
                room: room.into(),
                muted,
            },
        )?;
        self.check_seat(who, (room, "mute"))?;
        let created = self.check_creation(who, room)?;
        self.write_noting_creation((who, room), created, || {
            self.store
                .set_muted(Seat::new(room, &who.member), muted, self.now())
        })
    }

    pub fn read(&self, who: &Principal, room: &str, advance: bool) -> Result<Vec<Message>> {
        self.admit(who, room, Operation::read(room, advance))?;
        self.read_admitted(who, room, advance)
    }

    /// The body of `read` once the caller was admitted for it.
    fn read_admitted(&self, who: &Principal, room: &str, advance: bool) -> Result<Vec<Message>> {
        let at = Seat::new(room, &who.member);
        // a librarian only looks: its peek must not refresh its presence or make it a member (#499). Nor does anyone's
        // read of a room that was never made (#2339)
        if self.is_new_room(room)? || (!advance && self.is_librarian(&who.member)?) {
            return self.peek_quietly(who, room);
        }
        self.check_seat(who, (room, "read"))?;
        let seen = Self::without_canary(self.store.read(at, advance, self.now())?);
        self.mark_advisory(room, seen)
    }

    /// Read the unread messages with `seq` up to `through` and move the read cursor to the last of them, never past it
    /// (#1390): what a bounded `read` or `wait` marks read is exactly what it showed. The admission is the one of a
    /// read that advances. A librarian's peek writes nothing, as in `read`.
    pub fn read_through(&self, who: &Principal, room: &str, through: i64) -> Result<Vec<Message>> {
        self.admit(who, room, Operation::read(room, true))?;
        if self.is_new_room(room)? {
            return Ok(Vec::new());
        }
        self.check_seat(who, (room, "read"))?;
        let at = Seat::new(room, &who.member);
        let now = self.now();
        let unread: Vec<Message> = self
            .store
            .read(at, false, now)?
            .into_iter()
            .filter(|m| m.seq <= through)
            .collect();
        // the cursor follows the last row taken, a canary included, as an advancing read does
        if let Some(last) = unread.last() {
            self.store.advance_cursor(at, Seq(last.seq), now)?;
        }
        self.mark_advisory(room, Self::without_canary(unread))
    }

    /// The count of other members' messages the caller has not been shown, when the post it just made is its first
    /// in `room` and nothing of the room was ever shown to it (#1411): no read, no hook digest, no wait or wake.
    /// Zero in every other case, so the CLI prints its one-time notice exactly once and never to a member that has
    /// read. Moves no cursor; it is the guarded peek the caller could make itself (`read --count`).
    pub fn first_post_unread(&self, who: &Principal, room: &str) -> Result<usize> {
        check_member(who)?;
        check_room(room)?;
        // Admission comes first, as for a read, so a refused caller reaches nothing and the guard is asked once. Then
        // the cheap checks; only a caller that passes them has the unread list loaded to be counted (#1415: a member
        // that posts often and never reads must not pay a scan of everything waiting on every post).
        self.admit(who, room, Operation::read(room, false))?;
        let shown = self
            .store
            .member_cursors(room)?
            .into_iter()
            .any(|c| c.name == who.member && (c.read > 0 || c.hook > 0 || c.polled > 0));
        if shown || self.store.own_post_count(room, &who.member)? != 1 {
            return Ok(0);
        }
        let unread = self.read_admitted(who, room, false)?;
        Ok(unread
            .iter()
            .filter(|m| crate::domain::is_mail(m, &who.member, room))
            .count())
    }

    /// The unread messages without touching presence, membership or any position: a librarian's peek (#499, #750),
    /// and anyone's look at a room that was never made (#2339).
    fn peek_quietly(&self, who: &Principal, room: &str) -> Result<Vec<Message>> {
        let seen = Self::without_canary(self.store.look(Seat::new(room, &who.member), self.now())?);
        self.mark_advisory(room, seen)
    }

    /// What a `wait` should consider: unread messages it has not yet looked at. Moves no cursor; refreshes presence,
    /// except in a room that was never made.
    pub fn wait_poll(&self, who: &Principal, room: &str) -> Result<Vec<Message>> {
        self.admit(who, room, Operation::read(room, false))?;
        if self.is_new_room(room)? || self.is_librarian(&who.member)? {
            return self.peek_quietly(who, room);
        }
        self.check_seat(who, (room, "read"))?;
        let seen = Self::without_canary(
            self.store
                .wait_poll(Seat::new(room, &who.member), self.now())?,
        );
        self.mark_advisory(room, seen)
    }

    /// How many unread messages would wake the caller in a room: from others, past both cursors, and only those
    /// that mention the caller when it muted the room. Moves no cursor; refreshes presence, so a session that sits
    /// in a watcher is not taken for gone (#37, #39).
    pub fn wakeable(&self, who: &Principal, room: &str) -> Result<usize> {
        Ok(self.wake_summary(who, room)?.0)
    }

    /// The unread messages of the room that may wake the caller (the view and the default narrowing applied); moves no
    /// cursor. The one place the wake's candidates are read, for the count and for the reason.
    fn wake_unread(&self, who: &Principal, room: &str) -> Result<Vec<Message>> {
        self.admit(who, room, Operation::read(room, false))?;
        self.sweep_ask_routes(room);
        let unread = if self.is_new_room(room)? || self.is_librarian(&who.member)? {
            self.store.look(Seat::new(room, &who.member), self.now())?
        } else {
            self.check_seat(who, (room, "read"))?;
            self.store
                .wake_poll(Seat::new(room, &who.member), self.now())?
        };
        let mut unread = Self::without_canary(unread);
        unread.retain(|m| crate::domain::is_mail(m, &who.member, room));
        self.wake_visible(who, room, unread)
    }

    /// The unread messages that would wake the caller, oldest first, with their text: what a push shows (#3180). Moves no
    /// cursor; the admission is that of a read that does not advance.
    pub fn wake_unread_messages(&self, who: &Principal, room: &str) -> Result<Vec<Message>> {
        self.wake_unread(who, room)
    }

    /// Why the caller would be woken by the room's unread messages, by kind (#2772): counts and ask numbers only, never
    /// text or a sender. Empty when the wake comes from a view the member chose and not from mail for it.
    pub fn wake_why(&self, who: &Principal, room: &str) -> Result<crate::domain::WakeWhy> {
        let unread = self.wake_unread(who, room)?;
        let routed = self.routed_asks(room, &who.member)?;
        let own = if unread
            .iter()
            .any(|m| crate::domain::helper_word_target(&m.body).is_some())
        {
            self.own_ask_seqs(room, &who.member)?
        } else {
            Vec::new()
        };
        let mut why = crate::domain::WakeWhy::default();
        for m in &unread {
            if crate::domain::valid_name(&m.sender) && !why.from.contains(&m.sender) {
                why.from.push(m.sender.clone());
            }
            if let Some(n) = crate::domain::helper_word_target(&m.body).filter(|n| own.contains(n))
            {
                why.on_own_ask.push(n);
            } else if routed.contains(&m.seq) {
                why.routed.push(m.seq);
            } else if crate::domain::mentions(&m.body, &who.member) {
                why.mentions += 1;
            } else if super::delivery::is_broadcast(m) {
                why.broadcasts += 1;
            }
        }
        Ok(why)
    }

    /// `wakeable` plus the newest wakeable seq (0 when none), so a watcher can word a pointer that differs every
    /// time (Claude Code drops a nudge identical to a recent one, #550).
    pub fn wake_summary(&self, who: &Principal, room: &str) -> Result<(usize, i64)> {
        let unread = self.wake_unread(who, room)?;
        let muted = self.store.is_muted(Seat::new(room, &who.member))?;
        // an ask routed to the caller wakes it even in a muted room (#1407)
        let routed = if muted {
            self.routed_asks(room, &who.member)?
        } else {
            Vec::new()
        };
        let counted = unread.iter().filter(|m| {
            !muted || crate::domain::mentions(&m.body, &who.member) || routed.contains(&m.seq)
        });
        let (n, last) = counted.fold((0, 0), |(n, last), m| (n + 1, last.max(m.seq)));
        // an ask escalated to the caller after it was posted is behind its cursors; it wakes the caller once (#1407)
        let late = self.untold_escalations(room, &who.member, 2)?;
        let late = late
            .iter()
            .filter(|a| !unread.iter().any(|m| m.seq == a.seq));
        let (n, last) = late.fold((n, last), |(n, last), a| (n + 1, last.max(a.seq)));
        // a question escalated to the caller (#2767) wakes it once as well, and is no ask
        let questions = self.untold_question_escalations(room, &who.member, 2)?;
        let questions = questions
            .iter()
            .filter(|q| !unread.iter().any(|m| m.seq == q.seq));
        Ok(questions.fold((n, last), |(n, last), q| (n + 1, last.max(q.seq))))
    }

    /// Record that a watcher pointed at everything unread in the room, so it does not wake the caller for those
    /// again. The messages stay unread, and `wait` and `read` still see them. False when there was nothing left to
    /// record: another watcher of the same member got there first, so this one has nothing new to say (#3180).
    pub fn wake_mark(&self, who: &Principal, room: &str) -> Result<bool> {
        self.admit(who, room, Operation::read(room, false))?;
        // a librarian writes no position and refreshes no presence (#750); nor is one written for a room that was
        // never made (#2339)
        if self.is_new_room(room)? || self.is_librarian(&who.member)? {
            return Ok(true);
        }
        self.check_seat(who, (room, "read"))?;
        let now = self.now();
        let told: Vec<i64> = self
            .untold_escalations(room, &who.member, 2)?
            .iter()
            .map(|a| a.seq)
            .chain(
                self.untold_question_escalations(room, &who.member, 2)?
                    .iter()
                    .map(|q| q.seq),
            )
            .collect();
        let told = !told.is_empty() && self.store.mark_told(room, &who.member, &told, 2)?;
        let unread = self.store.wake_poll(Seat::new(room, &who.member), now)?;
        let moved = match unread.iter().map(|m| m.seq).max() {
            Some(last) => self
                .store
                .wake_seen(Seat::new(room, &who.member), Seq(last), now)?,
            None => false,
        };
        Ok(told || moved)
    }

    /// Record that a `wait` looked at the room up to `seq`; the messages stay unread.
    pub fn wait_seen(&self, who: &Principal, room: &str, seq: i64) -> Result<()> {
        self.admit(who, room, Operation::read(room, false))?;
        if self.is_new_room(room)? || self.is_librarian(&who.member)? {
            return Ok(());
        }
        self.check_seat(who, (room, "read"))?;
        self.store
            .wait_seen(Seat::new(room, &who.member), Seq(seq), self.now())
    }

    /// Messages after `after_seq`, oldest first, at most `limit`, from every sender including the caller.
    /// No cursor or presence side effects; the guard sees a `Subscribe` operation.
    pub fn tail(&self, who: &Principal, room: &str, range: (i64, usize)) -> Result<Vec<Message>> {
        Ok(self.tail_scan(who, room, range)?.0)
    }

    /// `tail`, plus how far the scan went: the number of rows the store returned and the highest `seq` among them
    /// (`after_seq` when none). A reader that pages by `seq` must advance by this, not by the last message shown, or a
    /// page that held only a canary (#954) looks empty and the reader never moves on.
    pub(crate) fn tail_scan(
        &self,
        who: &Principal,
        room: &str,
        (after_seq, limit): (i64, usize),
    ) -> Result<(Vec<Message>, usize, i64)> {
        Self::check_tail_range(after_seq, limit)?;
        // the same admission as `head`: the stops, the direct-message pair and the clearance, then the guard (#1196)
        self.admit(who, room, Operation::Subscribe { room: room.into() })?;
        self.scan_tail(room, (after_seq, limit))
    }

    /// `tail_scan` for the human's floor acts (`klatch admin export`, #1196): the room's rows whoever the room belongs
    /// to, a direct message included. It is an admin act (`tail`) that goes through the role check and the guard, so
    /// on a members' gateway only the admin agent holds it, and it is a named method of its own: nothing a member
    /// reaches (`tail`, `tail_scan`, the stream, `history`) goes through it, and no principal name unlocks it.
    pub fn admin_tail_scan(
        &self,
        who: &Principal,
        room: &str,
        (after_seq, limit): (i64, usize),
    ) -> Result<(Vec<Message>, usize, i64)> {
        check_member(who)?;
        check_room(room)?;
        Self::check_tail_range(after_seq, limit)?;
        self.check_guard(who, &Operation::admin("tail", room))?;
        self.scan_tail(room, (after_seq, limit))
    }

    fn check_tail_range(after_seq: i64, limit: usize) -> Result<()> {
        if after_seq < 0 || limit == 0 {
            return Err(Error::Invalid("bad tail range".into()));
        }
        Ok(())
    }

    fn scan_tail(
        &self,
        room: &str,
        (after_seq, limit): (i64, usize),
    ) -> Result<(Vec<Message>, usize, i64)> {
        let rows = self.store.tail(room, after_seq, limit)?;
        let (scanned, last) = (rows.len(), rows.last().map_or(after_seq, |m| m.seq));
        let shown = self.mark_advisory(room, Self::without_canary(rows))?;
        Ok((shown, scanned, last))
    }

    /// The store's change token (#616): differs after any other connection commits, says nothing about what. It is no
    /// read, so it asks nothing of the guard; a wake still goes through the checked poll.
    pub fn change_token(&self) -> Option<u64> {
        self.store.change_token()
    }

    /// The room's highest `seq`, 0 when empty; the guard sees a `Subscribe` operation.
    pub fn head(&self, who: &Principal, room: &str) -> Result<i64> {
        self.admit(who, room, Operation::Subscribe { room: room.into() })?;
        self.store.head(room)
    }

    /// Acknowledge messages up to `seq`: moves the caller's read cursor forward, never past the head. It writes a
    /// member row, so it has the same admission as `head`: the stops, the run, the direct-message pair and the
    /// clearance, then the guard (#2341). A closed room stays readable and can be acknowledged. A room that was never
    /// made has nothing to acknowledge and gets no member row (#2339).
    pub fn ack(&self, who: &Principal, room: &str, seq: i64) -> Result<()> {
        if seq < 0 {
            return Err(Error::Invalid("bad acknowledgement".into()));
        }
        self.admit(who, room, Operation::Ack { room: room.into() })?;
        if self.is_new_room(room)? {
            return Ok(());
        }
        self.check_seat(who, (room, "ack"))?;
        self.store
            .advance_cursor(Seat::new(room, &who.member), Seq(seq), self.now())
    }
}

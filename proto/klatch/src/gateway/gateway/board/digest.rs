//! The hook digest: unread messages, claim changes and the backlog for every room a member joined.

use super::*;

/// What one pass of the digest over a member's rooms carries: who it is for, whether it lists the backlog, and the
/// time it was taken.
#[derive(Clone, Copy)]
struct Walk<'a> {
    who: &'a Principal,
    backlog: bool,
    now: i64,
}

impl<S: Store> Gateway<S> {
    /// The messages a hook shows for a room: all of them, or only those that mention the caller when it muted the
    /// room. A hook shows each message once and leaves the read cursor alone, so a muted-out message stays readable.
    pub(super) fn digest_messages(
        &self,
        who: &Principal,
        asks: &RoomAsks,
        now: i64,
    ) -> Result<(Vec<Message>, Hidden)> {
        let room = asks.room;
        self.sweep_ask_routes_in(asks);
        let mut messages = self.store.hook_read(Seat::new(room, &who.member), now)?;
        messages.retain(|m| crate::domain::is_mail(m, &who.member, room));
        let outside = self.hidden_count(who, asks, messages.clone())?;
        let messages = self.in_view_of(who, asks, messages)?;
        let messages = self.mark_advisory(room, messages)?;
        if !self.store.is_muted(Seat::new(room, &who.member))? {
            return Ok((messages, outside));
        }
        // a mute holds back what is not addressed to the member; an ask routed to it is addressed (#1407)
        let routed = self.routed_asks_in(asks, &who.member)?;
        Ok((
            messages
                .into_iter()
                .filter(|m| {
                    crate::domain::mentions(&m.body, &who.member) || routed.contains(&m.seq)
                })
                .collect(),
            outside,
        ))
    }

    /// The `seq`s of `messages` that are addressed to the caller: it is mentioned, the message is a broadcast (kind `broadcast`, or `@all`), or the room is a direct message with
    /// the caller in it. A busy hook digest keeps these before newer messages (#185).
    pub(super) fn addressed_seqs(
        &self,
        who: &Principal,
        asks: &RoomAsks,
        messages: &[Message],
    ) -> Result<Vec<i64>> {
        let dm = self.dm_pair(asks.room)?.is_some();
        let routed = self.routed_asks_in(asks, &who.member)?;
        Ok(messages
            .iter()
            .filter(|m| {
                dm || crate::domain::mentions(&m.body, &who.member)
                    || super::super::delivery::is_broadcast(m)
                    || routed.contains(&m.seq)
            })
            .map(|m| m.seq)
            .collect())
    }

    /// The stop-waiting notes derived from the room as it is now (#789): see `domain::derived_asks_notes`. Nothing is
    /// stored, so the same lines come at every digest while the condition holds. A room with no open ask has none.
    pub(super) fn asks_notes(&self, open: &RoomAsks, me: &str, now: i64) -> Result<Vec<String>> {
        let room = open.room;
        let asks = open.get(&self.store)?;
        if asks.is_empty() {
            return Ok(Vec::new());
        }
        let claims = self.store.claims(room, now)?;
        let head = self.store.head(room)?;
        let window = crate::domain::SERVED_WINDOW as i64;
        let recent = Self::without_canary(self.store.tail(
            room,
            (head - window).max(0),
            crate::domain::SERVED_WINDOW,
        )?);
        let served = crate::domain::served_by(&recent, (asks, &claims), (me, now));
        let members = self.store.members(room)?;
        let exited = self.exited_askers(&served, &members, now)?;
        Ok(crate::domain::derived_asks_notes(
            &crate::domain::AsksView {
                asks,
                claims: &claims,
                served: &served,
                members: &members,
                exited: &exited,
                me,
                now,
                with_cycles: true,
            },
        ))
    }

    /// Unread messages and others' claims for every room the caller has joined. A room the guard refuses
    /// is reported in `refused`, never dropped silently; store failures are errors.
    pub fn digest(&self, who: &Principal) -> Result<Digest> {
        self.digest_with(who, false)
    }

    /// `digest`, optionally with the backlog of open unclaimed asks from others (for a session start).
    pub fn digest_with(&self, who: &Principal, backlog: bool) -> Result<Digest> {
        check_member(who)?;
        // the retry ladder of internal delivery tracking (#2769) is checked now and then, from any member's hook
        let _ = self.retry_due();
        let now = self.now();
        let mut rooms = Vec::new();
        let mut refused = Vec::new();
        // the working rooms of closed asks this member is still to leave (#2973)
        let exits = self.store.ask_exits_due(&who.member)?;
        for room in self.store.rooms_in(&who.member)? {
            let op = Operation::Read {
                room: room.clone(),
                advance: true,
            };
            let seat = Seat::new(&room, &who.member);
            if let Err(e) = self.authorize_quietly(who, &op) {
                // the same refusal is said once and again only when its reason changes (#1417)
                let fp = crate::domain::notes_fingerprint(&[e.to_string()]);
                if self
                    .store
                    .note_due(seat, crate::store::NoteKind::Refused, fp, backlog)?
                {
                    refused.push(Refused {
                        room,
                        reason: e.to_string(),
                    });
                }
                continue;
            }
            self.store
                .note_due(seat, crate::store::NoteKind::Refused, 0, backlog)?;
            let leaving = exits.contains(&room).then(|| room.clone());
            rooms.push(self.digest_room(Walk { who, backlog, now }, room)?);
            if let Some(room) = leaving {
                // never fails a hook: the member just stays
                let _ = self.recheck_ask_exit(&room, &who.member);
            }
        }
        // the seats this member released that left unread mail, said once as a line with a name and a count (#2771);
        // it rides with the first room's notes, and is taken only when there is a room to carry it
        if let Some(first) = rooms.first_mut() {
            first
                .asks_notes
                .extend(self.seat_forward_lines(&who.member));
        }
        Ok(Digest {
            rooms,
            refused,
            now,
        })
    }

    /// The lines for the dynamic seats `member` released that left unread messages: a fixed template over a validated
    /// name and a count, never a message or a room, each said once. Telling never fails a hook.
    fn seat_forward_lines(&self, member: &str) -> Vec<String> {
        self.store
            .take_seat_forwards(member)
            .unwrap_or_default()
            .into_iter()
            .map(|(name, unread)| crate::domain::forwarded_line(&name, unread))
            .collect()
    }

    /// The digest of one room the guard allows: its messages, claim changes, asks and notices.
    fn digest_room(&self, walk: Walk, room: String) -> Result<RoomDigest> {
        let Walk { who, backlog, now } = walk;
        let at_start = backlog;
        // the room's open asks are read once, the first time any of the steps below needs them (#2562)
        let open = RoomAsks::new(&room, now);
        let (messages, outside_view) = self.digest_messages(who, &open, now)?;
        let addressed = self.addressed_seqs(who, &open, &messages)?;
        // asks for the member, direct messages and the like come before chatter when the digest is full (#1405)
        let ranks = self.importances_in(who, &open, &messages)?;
        let dm_peer = self.dm_peer(who, &room)?;
        let move_to_dm = if dm_peer.is_none() {
            self.long_exchange(who, &room, &messages)?
        } else {
            None
        };
        let changes = self.store.claim_changes(&room, &who.member, now)?;
        let stale_after = self.settings_of(&room)?.stale_secs;
        let reports = self.store.ask_reports_over(
            Seat::new(&room, &who.member),
            now,
            stale_after,
            open.get(&self.store)?,
        )?;
        let aged = self.store.claim_ages(&room, &who.member, now)?;
        let cycles = self.store.deadlock_notices(&room, &who.member, now)?;
        // a note that holds is said once and again only when it changes (#1417); a session start says it again
        let mut asks_notes = self.asks_notes(&open, &who.member, now)?;
        // the open questions, read once for the addressee's line and the session start pointer (#2767)
        let open_now = self.store.open_questions(&room, now, false)?;
        let mut addressed_questions = questions_to(&who.member, &open_now);
        // a note or an addressed question that holds is said once and again only when the set changes (#1417); a
        // session start says it again
        let mut held = asks_notes.clone();
        held.extend(
            addressed_questions
                .iter()
                .map(|q| format!("question #{}", q.seq)),
        );
        let fp = crate::domain::notes_fingerprint(&held);
        let seat = Seat::new(&room, &who.member);
        if !self
            .store
            .note_due(seat, crate::store::NoteKind::Asks, fp, backlog)?
        {
            asks_notes.clear();
            addressed_questions.clear();
        }
        // the end-of-ladder line for a message the caller sent and the still unread line for one sent to it (#2769); each
        // is said once, so it is added after the fingerprint gate above, and tracking never fails a hook
        asks_notes.extend(self.delivery_lines(&room, &who.member).unwrap_or_default());
        asks_notes.extend(self.overlap_lines(&room, &who.member));
        let crossings = self.crossing_notices(&room, &who.member)?;
        let unowned_prs = if backlog {
            let mut prs = self.open_prs_of(&room, now)?;
            prs.retain(|p| p.holder.is_none() && !p.collapsed(now));
            prs
        } else {
            Vec::new()
        };
        let backlog = self.room_backlog(walk, &open, &messages)?;
        let questions = self.room_questions(who, &room, &messages)?;
        // the message and the escalation line already tell of their own questions
        addressed_questions.retain(|q| {
            !messages.iter().any(|m| m.seq == q.seq) && !questions.iter().any(|e| e.seq == q.seq)
        });
        let open_questions = if at_start {
            question_pointers(
                &who.member,
                open_now,
                (&messages, &questions, &addressed_questions),
            )
        } else {
            Vec::new()
        };
        Ok(RoomDigest {
            room,
            messages,
            outside_view,
            addressed,
            ranks,
            claims: changes.added,
            released: changes.released,
            stale: reports.stale,
            backlog,
            questions,
            open_questions,
            addressed_questions,
            escalated: reports.escalated,
            lapsed: reports.lapsed,
            aged,
            cycles,
            asks_notes,
            crossings,
            unowned_prs,
            dm_peer,
            move_to_dm,
        })
    }

    /// The questions escalated to the caller as a coordinator after they were posted (#2767), each listed once. One
    /// already among `messages` is told by the message itself.
    fn room_questions(
        &self,
        who: &Principal,
        room: &str,
        messages: &[Message],
    ) -> Result<Vec<crate::domain::OpenQuestion>> {
        let late = self.untold_question_escalations(room, &who.member, 1)?;
        if late.is_empty() {
            return Ok(late);
        }
        let told: Vec<i64> = late.iter().map(|q| q.seq).collect();
        self.store.mark_told(room, &who.member, &told, 1)?;
        Ok(late
            .into_iter()
            .filter(|q| !messages.iter().any(|m| m.seq == q.seq))
            .collect())
    }

    /// The open unclaimed asks from others (when the digest asks for the backlog), and the asks escalated to the
    /// caller after they were posted, which are behind its cursors: each is listed once, like the backlog (#1407).
    fn room_backlog(
        &self,
        walk: Walk,
        open: &RoomAsks,
        messages: &[Message],
    ) -> Result<Vec<crate::domain::OpenAsk>> {
        let Walk {
            who,
            backlog: wanted,
            ..
        } = walk;
        let room = open.room;
        let mut backlog: Vec<crate::domain::OpenAsk> = if wanted {
            open.get(&self.store)?
                .iter()
                .filter(|a| a.sender != who.member && !a.claimed)
                .cloned()
                .collect()
        } else {
            Vec::new()
        };
        let late = self.untold_escalations_in(open, &who.member, 1)?;
        if !late.is_empty() {
            let told: Vec<i64> = late.iter().map(|a| a.seq).collect();
            for a in late {
                if !backlog.iter().any(|b| b.seq == a.seq)
                    && !messages.iter().any(|m| m.seq == a.seq)
                {
                    backlog.push(a);
                }
            }
            self.store.mark_told(room, &who.member, &told, 1)?;
        }
        Ok(backlog)
    }
}

/// The open questions of others addressed to `member`, by name or by an `@` mention (#2767).
fn questions_to(
    member: &str,
    open: &[crate::domain::OpenQuestion],
) -> Vec<crate::domain::OpenQuestion> {
    open.iter()
        .filter(|q| {
            q.sender != member
                && (q.to.as_deref() == Some(member) || crate::domain::mentions(&q.text, member))
        })
        .cloned()
        .collect()
}

/// The open questions from others, for the session start pointer (#2767): numbers and senders, which the digest
/// prints without the text. One already among the messages, told as an escalation or addressed to the member has its
/// own line.
fn question_pointers(
    member: &str,
    open: Vec<crate::domain::OpenQuestion>,
    shown: (
        &[Message],
        &[crate::domain::OpenQuestion],
        &[crate::domain::OpenQuestion],
    ),
) -> Vec<crate::domain::OpenQuestion> {
    let (messages, escalated, addressed) = shown;
    open.into_iter()
        .filter(|q| {
            q.sender != member
                && !messages.iter().any(|m| m.seq == q.seq)
                && !escalated.iter().chain(addressed).any(|e| e.seq == q.seq)
        })
        .collect()
}

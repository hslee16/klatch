//! An unanswered addressed question escalates (#2767, owner answer Q4 of 2026-12-13): once it has waited the quiet
//! period (`QUESTION_QUIET_SECS`) with no answer, it is addressed to the coordinators too, once, the way an ask nobody
//! took is (`ask_routing`). The coordinators are the admin agent and the integrator that may read the room; for now
//! that is the whole step (a model or a panel of judges may replace it later, not decided).
//!
//! It reuses the ask routing rows (`ask_routes`, `ask_route_events`, the told bits), so there is no schema change: the
//! question's message number is the key, as an ask's is. What differs is what the coordinator is told. A question is
//! not an ask, so it never reaches `routed_asks`, the open-ask counts, a claim or the board's asks; the coordinator
//! sees one line in its digest and is woken once, and owes nothing (it may answer, or promote it with `ask
//! --from-question`, as any member may). A question with no addressee (a topic question) is not escalated: it stays
//! on the board (owner answer Q5).
//!
//! What it never does: post, answer, promote or close anything on a member's behalf, or address the asker, the
//! addressee or a member that cannot read the room.

use super::*;
use crate::domain::{ESCALATED, OpenQuestion, RouteKind};

impl<S: Store> Gateway<S> {
    /// Escalate the addressed questions of `room` that passed the quiet period, once each. Run where the room is looked
    /// at (a digest, a stuck listing); an error is dropped, as in `sweep_ask_routes`.
    pub(super) fn sweep_question_escalations(&self, room: &str) {
        let _ = self.try_sweep_questions(room);
    }

    fn try_sweep_questions(&self, room: &str) -> Result<()> {
        if !self.routing_on(room)? || self.dm_pair(room)?.is_some() {
            return Ok(());
        }
        let now = self.now();
        let due: Vec<OpenQuestion> = self
            .store
            .open_questions(room, now, false)?
            .into_iter()
            .filter(|q| q.to.is_some() && q.unanswered(now))
            .collect();
        if due.is_empty() {
            return Ok(());
        }
        let events = self.store.open_route_events(room)?;
        for q in due {
            if !events.iter().any(|(s, o, _)| *s == q.seq && o == ESCALATED) {
                self.escalate_question(room, &q, now)?;
            }
        }
        Ok(())
    }

    /// Address `q` to the coordinators of the room that may read it (not its asker, not its addressee), and record it
    /// once; the count is how many were reached.
    fn escalate_question(&self, room: &str, q: &OpenQuestion, now: i64) -> Result<()> {
        let mut to = Vec::new();
        for m in self.store.members(room)? {
            if m.name == q.sender
                || q.to.as_deref() == Some(m.name.as_str())
                || !matches!(self.role_of(&m.name)?, Some(Role::Admin | Role::Integrator))
            {
                continue;
            }
            if self
                .could_read_of((room, &m.name), q.seq)?
                .blockers
                .is_empty()
            {
                to.push((m.name, RouteKind::Coordinator));
            }
        }
        if self.store.note_route_outcome(
            room,
            q.seq,
            ESCALATED,
            i64::try_from(to.len()).unwrap_or(0),
            now,
        )? {
            self.store.add_ask_routes(room, q.seq, &to, now)?;
        }
        Ok(())
    }

    /// The open questions escalated to `member` that surface `bit` (1 digest, 2 wake) has not pointed out yet, other
    /// than its own and those among `shown` (messages the caller sees anyway). Like `untold_escalations` for asks.
    pub(super) fn untold_question_escalations(
        &self,
        room: &str,
        member: &str,
        bit: i64,
    ) -> Result<Vec<OpenQuestion>> {
        let seqs = self.store.untold_routes(room, member, bit)?;
        if seqs.is_empty() {
            return Ok(Vec::new());
        }
        Ok(self
            .store
            .open_questions(room, self.now(), false)?
            .into_iter()
            .filter(|q| q.sender != member && seqs.contains(&q.seq))
            .collect())
    }
}

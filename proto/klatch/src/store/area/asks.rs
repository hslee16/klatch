//! The `AskStore` area of the store seam; `Store` in the parent module combines every area.

use crate::domain::{AskRoom, OpenAsk, OpenQuestion, Result, open_asks};
use crate::store::Seat;
use crate::store::{ClaimStore, MessageStore};

/// What a digest tells a member about its own asks in one room: see `stale_asks`, `escalated_asks` and `lapsed_asks`.
#[derive(Debug, Default)]
pub struct AskReports {
    pub stale: Vec<OpenAsk>,
    pub escalated: Vec<OpenAsk>,
    pub lapsed: Vec<(OpenAsk, String)>,
}

pub trait AskStore: MessageStore + ClaimStore {
    /// Rooms whose name starts with `prefix`, with their member count and latest activity (a member seen or a
    /// message posted). The default knows none.
    fn rooms_with_prefix(&self, _prefix: &str) -> Result<Vec<AskRoom>> {
        Ok(Vec::new())
    }

    /// Of the rooms `names`, those somebody has joined, described as in `rooms_with_prefix`. A store overrides this to
    /// read only those rooms (#2973).
    fn rooms_named(&self, names: &[String]) -> Result<Vec<AskRoom>> {
        let mut out = Vec::new();
        for name in names {
            out.extend(
                self.rooms_with_prefix(name)?
                    .into_iter()
                    .find(|r| r.name == *name),
            );
        }
        Ok(out)
    }

    /// Asks nobody has answered or closed (DESIGN section 25.4), oldest first. A released claim does not end one.
    /// Each carries its working room, `ask-<N>`, if anyone has joined it.
    fn open_asks(&self, room: &str, now: i64) -> Result<Vec<OpenAsk>> {
        // by prefix at any depth, not from a tail window: an ask, an answer or a decline can be older than any window
        let messages = self.open_ask_words(room)?;
        let mut asks = open_asks(&messages, &self.claims(room, now)?);
        // what an ask carries is read for the open asks only; with none, nothing is read
        let seqs: Vec<i64> = asks.iter().map(|a| a.seq).collect();
        let rooms = if asks.is_empty() {
            Vec::new()
        } else {
            let names: Vec<String> = seqs.iter().map(|seq| format!("ask-{seq}")).collect();
            self.rooms_named(&names)?
        };
        let scopes = if asks.is_empty() {
            Vec::new()
        } else {
            self.ask_scopes(room, &seqs)?
        };
        let mut refs = if asks.is_empty() {
            Vec::new()
        } else {
            self.ask_refs(room, &seqs)?
        };
        for a in &mut asks {
            a.scope = scopes
                .iter()
                .find(|(seq, _)| *seq == a.seq)
                .map(|(_, scope)| scope.clone());
            a.refs = refs
                .iter()
                .position(|(seq, _)| *seq == a.seq)
                .map(|i| refs.swap_remove(i).1)
                .unwrap_or_default();
            a.room = rooms
                .iter()
                .find(|r| r.name == format!("ask-{}", a.seq))
                .cloned();
            self.attach_dm(a)?;
        }
        Ok(asks)
    }

    /// The questions of `room` nobody has answered, closed or promoted (#2767), oldest first; with `all`, also those
    /// past the 24 hour window and the promoted ones. Read by prefix at any depth, like `open_asks`.
    fn open_questions(&self, room: &str, now: i64, all: bool) -> Result<Vec<OpenQuestion>> {
        let messages = self.question_words(room)?;
        let mut found = crate::domain::open_questions(&messages, now, all);
        if !found.is_empty() {
            // the refs of #1318 come from the question's own record, as an ask's do
            let seqs: Vec<i64> = found.iter().map(|q| q.seq).collect();
            let mut refs = self.ask_refs(room, &seqs)?;
            for q in &mut found {
                q.refs = refs
                    .iter()
                    .position(|(seq, _)| *seq == q.seq)
                    .map(|i| refs.swap_remove(i).1)
                    .unwrap_or_default();
            }
        }
        Ok(found)
    }

    /// Remember the scope the asker declared on ask `seq` of `room` (#1171). A second call replaces the first. The
    /// default remembers nothing.
    fn set_ask_scope(&self, _room: &str, _seq: i64, _scope: &str) -> Result<()> {
        Ok(())
    }

    /// The declared scope of each of the asks `seqs` of `room` that has one, as (seq, scope) pairs (#1171). An ask
    /// without a declared scope has no pair. The default knows none.
    fn ask_scopes(&self, _room: &str, _seqs: &[i64]) -> Result<Vec<(i64, String)>> {
        Ok(Vec::new())
    }

    /// Remember the refs the asker attached to ask `seq` of `room` (#1318), in order. A second call replaces the first;
    /// an empty list clears them. The default remembers nothing.
    fn set_ask_refs(&self, _room: &str, _seq: i64, _refs: &[crate::domain::AskRef]) -> Result<()> {
        Ok(())
    }

    /// The refs of each of the asks `seqs` of `room` that carries any, as (seq, refs) pairs, each in the order given (#1318). An ask
    /// with none has no pair. The default knows none.
    fn ask_refs(
        &self,
        _room: &str,
        _seqs: &[i64],
    ) -> Result<Vec<(i64, Vec<crate::domain::AskRef>)>> {
        Ok(Vec::new())
    }

    /// Finds the dm a moved ask points at (#1188). The pointer stands only when that room exists with both members
    /// in it; otherwise it is dropped. Only the room's name, member count and latest timestamp are read, never a
    /// message.
    fn attach_dm(&self, ask: &mut OpenAsk) -> Result<()> {
        let Some(m) = ask.moved.as_mut() else {
            return Ok(());
        };
        let name = crate::domain::dm_room(&m.by, &m.with);
        m.room = self
            .rooms_named(std::slice::from_ref(&name))?
            .into_iter()
            .find(|r| r.members >= 2);
        if m.room.is_none() {
            ask.moved = None;
        }
        Ok(())
    }

    /// `member`'s own open asks whose claim lapsed without an answer (a helper that failed or vanished), not
    /// reported to it before for that lapse, with the holder whose lease ran out; remembers what it returned. An
    /// ask whose claim was released on purpose, or that is claimed again, is not a lapse. The default knows none.
    fn lapsed_asks(&self, _room: &str, _member: &str, _now: i64) -> Result<Vec<(OpenAsk, String)>> {
        Ok(Vec::new())
    }

    /// Of the asks `asks` that `at.member` serves, those it has not been told before that their asker's process
    /// exited (#2379); remembers what it returned. The default has no memory, so nothing is news: it must never
    /// repeat one, which would end every wait of that helper at once. The timeout's note still names the asker.
    fn first_exit_notices(&self, _at: Seat, _asks: &[i64]) -> Result<Vec<i64>> {
        Ok(Vec::new())
    }

    /// `member`'s own open asks that have had no claim for at least `after` seconds and were not reported to
    /// it before; remembers what it returned. The default remembers nothing and reports them every time.
    fn stale_asks(&self, at: Seat, now: i64, after: i64) -> Result<Vec<OpenAsk>> {
        Ok(self
            .open_asks(at.room, now)?
            .into_iter()
            .filter(|a| {
                a.sender == at.member
                    && !a.claimed
                    && a.waiting_on_asker.is_none()
                    && !a.room_active(now)
                    && now - a.ts >= a.stale_after(after)
            })
            .collect())
    }

    /// `member`'s own open asks that enough helpers declined as `cannot` (none busy or failed), not reported to it
    /// before; remembers what it returned. The default remembers nothing and reports them every time.
    fn escalated_asks(&self, room: &str, member: &str, now: i64) -> Result<Vec<OpenAsk>> {
        Ok(self
            .open_asks(room, now)?
            .into_iter()
            .filter(|a| a.sender == member && a.no_capable_member())
            .collect())
    }

    /// `stale_asks`, `escalated_asks` and `lapsed_asks` in one call, so a store can read the room once for all three
    /// (#2383). The default makes the three calls.
    fn ask_reports(&self, at: Seat, now: i64, stale_after: i64) -> Result<AskReports> {
        Ok(AskReports {
            stale: self.stale_asks(at, now, stale_after)?,
            escalated: self.escalated_asks(at.room, at.member, now)?,
            lapsed: self.lapsed_asks(at.room, at.member, now)?,
        })
    }

    /// `ask_reports` for a caller that has already read the room's open asks as of `now` (`open`, from `open_asks`),
    /// so the room is not read again to find them (#2562). A store that records the reports reads them again under
    /// its own lock, so a record is decided on what is open then. The default ignores `open`.
    fn ask_reports_over(
        &self,
        at: Seat,
        now: i64,
        stale_after: i64,
        _open: &[OpenAsk],
    ) -> Result<AskReports> {
        self.ask_reports(at, now, stale_after)
    }

    /// Record that ask `seq` of `room` was routed (#1407): the members it is addressed to, each with its kind, and the
    /// `routed` event with their count (zero is a real answer: nobody capable). Only the first call for an ask
    /// records anything; whether it did. Ids, member names and numbers, never text. The default records nothing.
    fn route_ask(
        &self,
        _room: &str,
        _seq: i64,
        _to: &[(String, crate::domain::RouteKind)],
        _now: i64,
    ) -> Result<bool> {
        Ok(false)
    }

    /// Address ask `seq` to more members after it was routed (the coordinators, once the lease ran out), without
    /// touching the earlier ones. The default records nothing.
    fn add_ask_routes(
        &self,
        _room: &str,
        _seq: i64,
        _to: &[(String, crate::domain::RouteKind)],
        _now: i64,
    ) -> Result<()> {
        Ok(())
    }

    /// Every addressing recorded for `room`, oldest ask first (#1407). The default knows none.
    fn ask_routes(&self, _room: &str) -> Result<Vec<crate::domain::AskRoute>> {
        Ok(Vec::new())
    }

    /// The routes of `member` in `ask_routes`, for a reader that acts on open asks only: a store with state about ended
    /// asks may leave theirs out, and need not read those of other members (#2973).
    fn open_ask_routes(&self, room: &str, member: &str) -> Result<Vec<crate::domain::AskRoute>> {
        let mut all = self.ask_routes(room)?;
        all.retain(|r| r.member == member);
        Ok(all)
    }

    /// Record a routing outcome (`taken`, `lapsed` or `escalated`) of ask `seq`, once per ask and outcome, with the
    /// number of members it concerns; whether this call was the first. The default records nothing.
    fn note_route_outcome(
        &self,
        _room: &str,
        _seq: i64,
        _outcome: &str,
        _n: i64,
        _now: i64,
    ) -> Result<bool> {
        Ok(false)
    }

    /// The outcomes recorded for ask `seq` of `room`, as words. The default knows none.
    fn route_outcomes(&self, _room: &str, _seq: i64) -> Result<Vec<String>> {
        Ok(Vec::new())
    }

    /// The asks of `room` that were addressed to `member` as a coordinator, after the ask was posted, and that surface
    /// `bit` (1 the hook digest, 2 the wake count) has not pointed out to it yet. The message itself is behind the
    /// member's cursors by then, so a later addressing needs this one more way to reach it. The default knows none.
    fn untold_routes(&self, _room: &str, _member: &str, _bit: i64) -> Result<Vec<i64>> {
        Ok(Vec::new())
    }

    /// Remember that surface `bit` pointed out these asks to `member`. True when this call was the first to mark one of
    /// them (#3180). The default remembers nothing, so it is always true.
    fn mark_told(&self, _room: &str, _member: &str, _seqs: &[i64], _bit: i64) -> Result<bool> {
        Ok(true)
    }

    /// Every routing event recorded for `room` as (seq, outcome, ts), by ask and time (#1407). The default knows none.
    fn route_events(&self, _room: &str) -> Result<Vec<(i64, String, i64)>> {
        Ok(Vec::new())
    }

    /// `route_events` without those of ended asks, where the store knows which ended (#2973). Those of a question
    /// are kept.
    fn open_route_events(&self, room: &str) -> Result<Vec<(i64, String, i64)>> {
        self.route_events(room)
    }
}

//! The claim and ask parts of the spy store.

use super::*;
use crate::domain::AskClaimants;

impl ClaimStore for SpyStore {
    fn record_claim_finished(&self, room: &str, owner: &str, now: i64) -> Result<()> {
        self.inner.record_claim_finished(room, owner, now)
    }

    fn claim(&self, request: &ClaimRequest, now: i64) -> Result<()> {
        self.gate()?;
        self.inner.claim(request, now)
    }

    fn take_passive_claim(
        &self,
        request: &ClaimRequest,
        now: i64,
    ) -> Result<crate::domain::PassiveTaken> {
        self.gate()?;
        self.inner.take_passive_claim(request, now)
    }

    fn release_passive_claims(&self, member: &str, now: i64) -> Result<usize> {
        self.gate()?;
        self.inner.release_passive_claims(member, now)
    }

    fn note_passive_failure(&self, now: i64) {
        self.inner.note_passive_failure(now);
    }

    fn ask_claimants(&self, room: &str) -> Result<AskClaimants> {
        self.gate()?;
        self.inner.ask_claimants(room)
    }

    fn release(&self, room: &str, owner: &str, path: &str) -> Result<()> {
        self.gate()?;
        self.inner.release(room, owner, path)
    }

    fn release_at(&self, room: &str, owner: &str, path: &str, now: i64) -> Result<()> {
        self.gate()?;
        self.inner.release_at(room, owner, path, now)
    }

    fn release_with(&self, release: &Release, now: i64) -> Result<()> {
        self.gate()?;
        self.inner.release_with(release, now)
    }

    fn pr_claims(&self, room: &str) -> Result<Vec<Claim>> {
        self.gate()?;
        self.inner.pr_claims(room)
    }

    fn last_release(&self, room: &str, path: &str) -> Result<Option<crate::domain::ReleaseNote>> {
        self.gate()?;
        self.inner.last_release(room, path)
    }

    fn release_member_claims(&self, member: &str, now: i64) -> Result<usize> {
        self.gate()?;
        self.inner.release_member_claims(member, now)
    }

    fn claim_owners(&self) -> Result<Vec<String>> {
        self.gate()?;
        self.inner.claim_owners()
    }

    fn retime_member_claims(&self, member: &str, until: i64, extend: bool) -> Result<usize> {
        self.gate()?;
        self.inner.retime_member_claims(member, until, extend)
    }

    fn shorten_member_claims_in(&self, room: &str, member: &str, until: i64) -> Result<usize> {
        self.gate()?;
        self.inner.shorten_member_claims_in(room, member, until)
    }

    fn claims(&self, room: &str, now: i64) -> Result<Vec<Claim>> {
        self.gate()?;
        self.inner.claims(room, now)
    }

    fn release_anchored(&self, anchor: &str, now: i64) -> Result<Vec<(String, String, String)>> {
        self.inner.release_anchored(anchor, now)
    }

    fn anchors_in_use(&self, now: i64) -> Result<Vec<String>> {
        self.inner.anchors_in_use(now)
    }

    fn claim_changes(
        &self,
        room: &str,
        member: &str,
        now: i64,
    ) -> Result<crate::domain::ClaimChanges> {
        self.gate()?;
        self.inner.claim_changes(room, member, now)
    }

    fn claim_ages(
        &self,
        room: &str,
        owner: &str,
        now: i64,
    ) -> Result<Vec<crate::domain::AgedClaim>> {
        self.gate()?;
        self.inner.claim_ages(room, owner, now)
    }

    fn wait_cycles(&self, room: &str, now: i64) -> Result<Vec<Vec<String>>> {
        self.gate()?;
        self.inner.wait_cycles(room, now)
    }

    fn claim_waits(&self, room: &str, now: i64) -> Result<Vec<crate::domain::ClaimWait>> {
        self.gate()?;
        self.inner.claim_waits(room, now)
    }

    fn note_yield_release(&self, room: &str, owner: &str, path: &str, now: i64) -> Result<()> {
        self.gate()?;
        self.inner.note_yield_release(room, owner, path, now)
    }

    fn claim_overwrites(&self, room: &str, now: i64) -> Result<Vec<(String, String, String)>> {
        self.gate()?;
        self.inner.claim_overwrites(room, now)
    }

    fn lapsed_claims(
        &self,
        room: &str,
        now: i64,
        window: (i64, usize),
    ) -> Result<Vec<(String, String, i64)>> {
        self.gate()?;
        self.inner.lapsed_claims(room, now, window)
    }

    fn deadlock_notices(
        &self,
        room: &str,
        member: &str,
        now: i64,
    ) -> Result<Vec<crate::domain::CycleNotice>> {
        self.gate()?;
        self.inner.deadlock_notices(room, member, now)
    }
}

impl AskStore for SpyStore {
    fn first_exit_notices(&self, at: Seat, asks: &[i64]) -> Result<Vec<i64>> {
        self.gate()?;
        self.inner.first_exit_notices(at, asks)
    }

    fn stale_asks(&self, at: Seat, now: i64, after: i64) -> Result<Vec<crate::domain::OpenAsk>> {
        self.gate()?;
        self.inner.stale_asks(at, now, after)
    }

    fn open_asks(&self, room: &str, now: i64) -> Result<Vec<crate::domain::OpenAsk>> {
        self.gate()?;
        self.open_ask_reads.set(self.open_ask_reads.get() + 1);
        self.inner.open_asks(room, now)
    }

    fn ask_reports_over(
        &self,
        at: Seat,
        now: i64,
        stale_after: i64,
        open: &[crate::domain::OpenAsk],
    ) -> Result<crate::store::AskReports> {
        self.gate()?;
        self.inner.ask_reports_over(at, now, stale_after, open)
    }

    fn lapsed_asks(
        &self,
        room: &str,
        member: &str,
        now: i64,
    ) -> Result<Vec<(crate::domain::OpenAsk, String)>> {
        self.gate()?;
        self.inner.lapsed_asks(room, member, now)
    }

    fn rooms_with_prefix(&self, prefix: &str) -> Result<Vec<crate::domain::AskRoom>> {
        self.gate()?;
        self.inner.rooms_with_prefix(prefix)
    }

    fn rooms_named(&self, names: &[String]) -> Result<Vec<crate::domain::AskRoom>> {
        self.gate()?;
        self.inner.rooms_named(names)
    }

    fn route_ask(
        &self,
        room: &str,
        seq: i64,
        to: &[(String, crate::domain::RouteKind)],
        now: i64,
    ) -> Result<bool> {
        self.gate()?;
        self.inner.route_ask(room, seq, to, now)
    }

    fn add_ask_routes(
        &self,
        room: &str,
        seq: i64,
        to: &[(String, crate::domain::RouteKind)],
        now: i64,
    ) -> Result<()> {
        self.gate()?;
        self.inner.add_ask_routes(room, seq, to, now)
    }

    fn ask_routes(&self, room: &str) -> Result<Vec<crate::domain::AskRoute>> {
        self.gate()?;
        self.inner.ask_routes(room)
    }

    fn note_route_outcome(
        &self,
        room: &str,
        seq: i64,
        outcome: &str,
        n: i64,
        now: i64,
    ) -> Result<bool> {
        self.gate()?;
        self.inner.note_route_outcome(room, seq, outcome, n, now)
    }

    fn untold_routes(&self, room: &str, member: &str, bit: i64) -> Result<Vec<i64>> {
        self.gate()?;
        self.inner.untold_routes(room, member, bit)
    }

    fn mark_told(&self, room: &str, member: &str, seqs: &[i64], bit: i64) -> Result<bool> {
        self.gate()?;
        self.inner.mark_told(room, member, seqs, bit)
    }

    fn route_events(&self, room: &str) -> Result<Vec<(i64, String, i64)>> {
        self.gate()?;
        self.inner.route_events(room)
    }

    fn route_outcomes(&self, room: &str, seq: i64) -> Result<Vec<String>> {
        self.gate()?;
        self.inner.route_outcomes(room, seq)
    }

    fn set_ask_scope(&self, room: &str, seq: i64, scope: &str) -> Result<()> {
        self.gate()?;
        self.inner.set_ask_scope(room, seq, scope)
    }

    fn ask_scopes(&self, room: &str, seqs: &[i64]) -> Result<Vec<(i64, String)>> {
        self.gate()?;
        self.inner.ask_scopes(room, seqs)
    }

    fn set_ask_refs(&self, room: &str, seq: i64, refs: &[crate::domain::AskRef]) -> Result<()> {
        self.gate()?;
        self.inner.set_ask_refs(room, seq, refs)
    }

    fn ask_refs(&self, room: &str, seqs: &[i64]) -> Result<Vec<(i64, Vec<crate::domain::AskRef>)>> {
        self.gate()?;
        self.inner.ask_refs(room, seqs)
    }
}

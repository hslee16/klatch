//! The `ClaimStore` area of the store seam; `Store` in the parent module combines every area.

use crate::domain::{AskClaimants, Claim, ClaimChanges, Error, PassiveTaken, ReleaseNote, Result};
use crate::store::{ClaimRequest, Release};

pub trait ClaimStore {
    /// Take an advisory claim; refuse with `Error::Conflict` if another member holds an overlapping one.
    /// Expired claims are purged first. Re-claiming your own path replaces it. A claim conflicts only with overlapping
    /// claims in the same scope or in the shared scope `*`, and a shared claim conflicts with every scope (DESIGN
    /// section 27).
    fn claim(&self, request: &ClaimRequest, now: i64) -> Result<()>;
    /// Keep the holder's private `overlap:` note (#3062): `ids` is the room, the holder and the member that tried,
    /// `claim` the holder's path and when it was taken.
    fn note_overlap(&self, _ids: (&str, &str, &str), _claim: (&str, i64), _now: i64) -> Result<()> {
        Ok(())
    }
    /// The `(claimer, path)` notes `holder` has not been told in `room`, each marked told.
    fn take_overlaps(
        &self,
        _room: &str,
        _holder: &str,
        _now: i64,
    ) -> Result<Vec<(String, String)>> {
        Ok(Vec::new())
    }

    /// Take a passive claim (#1401): like `claim`, but a refusal is a value, not an error, and it records no wait (the
    /// member already edited the file and waits for nothing, so it must not look like a deadlock to anyone), and a store
    /// that records claim events counts it apart from explicit claims. The default is `claim`.
    fn take_passive_claim(&self, request: &ClaimRequest, now: i64) -> Result<PassiveTaken> {
        match self.claim(request, now) {
            Ok(()) => Ok(PassiveTaken::Granted),
            Err(Error::Conflict {
                path,
                owner,
                secs_left,
                held_secs,
                ..
            }) => Ok(PassiveTaken::Refused {
                owner,
                path,
                held_secs,
                secs_left,
            }),
            Err(e) => Err(e),
        }
    }

    /// Release the claims `member` holds that passive claiming took (#1401), in every room; returns how many were still
    /// live. Explicit claims are never touched. The default releases nothing.
    fn release_passive_claims(&self, _member: &str, _now: i64) -> Result<usize> {
        Ok(0)
    }

    /// Note that a passive claim step failed (#1401), by event word, so the failure is counted and nothing else is
    /// kept. The default notes nothing.
    fn note_passive_failure(&self, _now: i64) {}

    /// Who claimed which ask of the room, kept after the claim is gone (#3253). The default records nobody.
    fn ask_claimants(&self, _room: &str) -> Result<AskClaimants> {
        Ok(AskClaimants::default())
    }

    /// Release a claim you hold; `Error::NotFound` if you hold none on that exact path.
    fn release(&self, room: &str, owner: &str, path: &str) -> Result<()>;

    /// The holder `owner` posted a `finished:` line in `room` (#3257): record how long its claim took, once per claim.
    /// The claim meant is its only live ticket claim, else its only live claim; otherwise nothing is recorded. The
    /// default records nothing.
    fn record_claim_finished(&self, _room: &str, _owner: &str, _now: i64) -> Result<()> {
        Ok(())
    }

    /// `release` at a known moment, so a store that records claim events can say how long the claim was held (#1386).
    /// The default is `release`.
    fn release_at(&self, room: &str, owner: &str, path: &str, _now: i64) -> Result<()> {
        self.release(room, owner, path)
    }

    /// `release` with a note on what the holder changed (#272), kept for those who saw the claim and for the next
    /// claimant of the path; an empty note clears an older one. The default drops the note.
    fn release_with(&self, release: &Release, _now: i64) -> Result<()> {
        self.release(release.room, release.owner, release.path)
    }

    /// The latest release of `path` that carried a note, if any. The default knows none.
    fn last_release(&self, _room: &str, _path: &str) -> Result<Option<ReleaseNote>> {
        Ok(None)
    }

    /// Release every live claim anchored to `anchor` (the work item was reported done) and clear the lapsed ones;
    /// returns `(room, path, owner)` of each live claim released. The default releases nothing.
    fn release_anchored(&self, _anchor: &str, _now: i64) -> Result<Vec<(String, String, String)>> {
        Ok(Vec::new())
    }

    /// The distinct anchors of live claims, sorted: what a poll has to ask about.
    fn anchors_in_use(&self, _now: i64) -> Result<Vec<String>> {
        Ok(Vec::new())
    }

    /// Release every claim `member` holds in every room, as when its session ends (#277): a member that has ended
    /// cannot be working. An `ask:<N>` claim ends as a lapse, so the asker is told that the helper's claim ended
    /// without an answer. Returns how many unexpired claims were released. The default releases nothing.
    fn release_member_claims(&self, _member: &str, _now: i64) -> Result<usize> {
        Ok(0)
    }

    /// Every member that holds a claim row, expired or not (an expired row stays until a claim attempt deletes it),
    /// ordered by name. For the lease rules (#304). The default knows none.
    fn claim_owners(&self) -> Result<Vec<String>> {
        Ok(Vec::new())
    }

    /// Move the expiry of `member`'s claims to `until`: later when `extend`, earlier otherwise, never the other
    /// way. `ask:<N>` claims keep their own lease. Returns how many rows changed. The default changes nothing.
    fn retime_member_claims(&self, _member: &str, _until: i64, _extend: bool) -> Result<usize> {
        Ok(0)
    }

    /// `retime_member_claims` earlier only, for `member`'s claims in one room (a room's own lease grace, #3187).
    /// `ask:<N>` claims keep their own lease. Returns how many rows changed. The default changes nothing.
    fn shorten_member_claims_in(&self, _room: &str, _member: &str, _until: i64) -> Result<usize> {
        Ok(0)
    }

    /// Unexpired claims in a room, ordered by path.
    fn claims(&self, room: &str, now: i64) -> Result<Vec<Claim>>;

    /// Other members' claims in a room that `member` has not been shown yet, and claims it was shown that are
    /// gone; remembers what it returned so the next call reports only what changed. A claim renewed with a new
    /// expiry counts as changed; the passing of time alone does not. The default remembers nothing and reports
    /// every other member's claim each time.
    fn claim_changes(&self, room: &str, member: &str, now: i64) -> Result<ClaimChanges> {
        Ok(ClaimChanges {
            added: self
                .claims(room, now)?
                .into_iter()
                .filter(|c| c.owner != member)
                .collect(),
            released: Vec::new(),
        })
    }

    /// The member's own live claims in a room that passed an age milestone (2 h, 8 h, then daily) since it was last
    /// told, each reported once (#547). The default reports nothing.
    fn claim_ages(
        &self,
        _room: &str,
        _owner: &str,
        _now: i64,
    ) -> Result<Vec<crate::domain::AgedClaim>> {
        Ok(Vec::new())
    }

    /// The member's own refused claims that a claim being taken by someone else has turned into a cycle of waits,
    /// each reported once (#648). The default reports nothing.
    /// The cycles of claim waits that stand in the room now (#271): each the sorted names of the members that wait on
    /// each other, directly or through others. Read only: it tells nothing once and marks nothing. The default knows
    /// none.
    fn wait_cycles(&self, _room: &str, _now: i64) -> Result<Vec<Vec<String>>> {
        Ok(Vec::new())
    }

    /// The members waiting on a live claim in the room now (#1725): each refused attempt still inside the wait window,
    /// once per live claim that blocks it, ordered by member, path and holder. Read only. The default knows none.
    fn claim_waits(&self, _room: &str, _now: i64) -> Result<Vec<crate::domain::ClaimWait>> {
        Ok(Vec::new())
    }

    /// Remember, before `owner` releases `path`, that it let go of a claim inside the window after it was a party to a
    /// claim deadlock (#909). The default remembers nothing.
    fn note_yield_release(&self, _room: &str, _owner: &str, _path: &str, _now: i64) -> Result<()> {
        Ok(())
    }

    /// The claims taken, within the window, on a path another member released after a deadlock yield (#909): `(path,
    /// previous, new)`, sorted. Read only. The default knows none.
    fn claim_overwrites(&self, _room: &str, _now: i64) -> Result<Vec<(String, String, String)>> {
        Ok(Vec::new())
    }

    /// Every claim ever taken on a `pr:N` path of `room` (#3248): the path, the first claimant, the latest reason and
    /// when it was first claimed, oldest first. `expires` is 0: these are records, not leases. The default knows none.
    fn pr_claims(&self, _room: &str) -> Result<Vec<Claim>> {
        Ok(Vec::new())
    }

    /// The named claims of `room` whose lease lapsed within `window` seconds before `now`, (recorded by the sweep in `claim_lapses`, #1586, or
    /// not swept yet) and whose holder has not posted `done` since taking them (#1339): `(path, holder, expires)`, newest lapse first,
    /// at most `limit`. Ask and passive claims are left out. Read only. The default knows none.
    fn lapsed_claims(
        &self,
        _room: &str,
        _now: i64,
        _window: (i64, usize),
    ) -> Result<Vec<(String, String, i64)>> {
        Ok(Vec::new())
    }

    fn deadlock_notices(
        &self,
        _room: &str,
        _member: &str,
        _now: i64,
    ) -> Result<Vec<crate::domain::CycleNotice>> {
        Ok(Vec::new())
    }
}

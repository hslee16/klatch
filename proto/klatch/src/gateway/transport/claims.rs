//! Claims on paths: take, release, notes, leases and anchors.

use super::Direct;
use crate::domain::Claim;
use crate::domain::Result;
use crate::gateway::ClaimSpec;
use crate::gateway::Gateway;
use crate::gateway::SharedTransport;
use crate::gateway::shared::forward;
use crate::gateway::shared::{Lend, Own};
use crate::store::Store;
use std::ops::Deref;

/// Claims on paths: take, release, notes, leases and anchors.
pub trait Claims {
    /// Take a claim (optionally shared with every scope).
    fn claim(&self, room: &str, spec: &ClaimSpec) -> Result<()>;
    /// Claim the repo-relative path of a file the caller just edited, for a short lease (#1401).
    fn passive_claim(&self, path: &str) -> Result<crate::domain::PassiveOutcome>;
    /// An edit was warned off `holder`'s claim taken at `since`: leave the holder its private note (#3062).
    fn note_overlap(&self, room: &str, holder: &str, since: i64) -> Result<()>;
    /// Release the passive claims the caller holds, never an explicit one; how many were live.
    fn release_passive(&self) -> Result<usize>;
    fn release(&self, room: &str, path: &str) -> Result<()>;
    /// `release` with a note on what the caller changed.
    fn release_with_note(&self, room: &str, path: &str, note: &str) -> Result<()>;
    /// The latest release of a path that carried a note.
    fn last_release(&self, room: &str, path: &str) -> Result<Option<crate::domain::ReleaseNote>>;
    /// Release every claim the caller holds in every room (its session ended); returns how many.
    fn release_all(&self) -> Result<usize>;
    /// A work item is done: release the claims anchored to it; returns how many (#746).
    fn anchor_done(&self, anchor: &str) -> Result<usize>;
    /// The lease a claim gets in a room: the one asked for, else the default for the path (the room's setting for an
    /// `ask:` claim) (#242).
    fn claim_ttl(&self, room: &str, path: &str, requested: Option<i64>) -> Result<i64>;
    fn claims(&self, room: &str) -> Result<Vec<Claim>>;
    /// Who waits on a live claim in a room: names, paths and seconds only (#1725).
    fn claim_waiters(&self, room: &str) -> Result<Vec<crate::domain::ClaimWait>>;
}

impl<S: Store, G: Deref<Target = Gateway<S>>> Claims for Direct<S, G> {
    fn claim(&self, room: &str, spec: &ClaimSpec) -> Result<()> {
        self.gateway.claim(&self.principal, room, spec)
    }
    fn passive_claim(&self, path: &str) -> Result<crate::domain::PassiveOutcome> {
        self.gateway.passive_claim(&self.principal, path)
    }
    fn note_overlap(&self, room: &str, holder: &str, since: i64) -> Result<()> {
        self.gateway
            .note_overlap(&self.principal, (room, holder), since)
    }
    fn release_passive(&self) -> Result<usize> {
        self.gateway.release_passive_claims(&self.principal)
    }
    fn release(&self, room: &str, path: &str) -> Result<()> {
        self.gateway.release(&self.principal, room, path)
    }
    fn release_with_note(&self, room: &str, path: &str, note: &str) -> Result<()> {
        self.gateway
            .release_with_note(&self.principal, (room, path), note)
    }
    fn last_release(&self, room: &str, path: &str) -> Result<Option<crate::domain::ReleaseNote>> {
        self.gateway.last_release(&self.principal, room, path)
    }
    fn release_all(&self) -> Result<usize> {
        self.gateway.release_all(&self.principal)
    }
    fn anchor_done(&self, anchor: &str) -> Result<usize> {
        self.gateway.anchor_done(&self.principal, anchor)
    }
    fn claim_ttl(&self, room: &str, path: &str, requested: Option<i64>) -> Result<i64> {
        self.gateway
            .claim_ttl_for(&self.principal, (room, path), requested)
    }
    fn claims(&self, room: &str) -> Result<Vec<Claim>> {
        self.gateway.claims(&self.principal, room)
    }
    fn claim_waiters(&self, room: &str) -> Result<Vec<crate::domain::ClaimWait>> {
        self.gateway.claim_waiters(&self.principal, room)
    }
}

impl Claims for SharedTransport {
    forward! {
        passive_claim(path: &str) -> Result<crate::domain::PassiveOutcome>;
        note_overlap(room: &str, holder: &str, since: i64) -> Result<()>;
        release_passive() -> Result<usize>;
        release(room: &str, path: &str) -> Result<()>;
        release_with_note(room: &str, path: &str, note: &str) -> Result<()>;
        last_release(room: &str, path: &str) -> Result<Option<crate::domain::ReleaseNote>>;
        release_all() -> Result<usize>;
        anchor_done(anchor: &str) -> Result<usize>;
        claim_ttl(room: &str, path: &str, requested: Option<i64>) -> Result<i64>;
        claims(room: &str) -> Result<Vec<crate::domain::Claim>>;
        claim_waiters(room: &str) -> Result<Vec<crate::domain::ClaimWait>>;
    }

    fn claim(&self, room: &str, spec: &ClaimSpec) -> Result<()> {
        let room = Own::own(&room);
        let (path, reason, anchor) = (
            Own::own(&spec.path),
            Own::own(&spec.reason),
            Own::own(&spec.anchor),
        );
        let (ttl, shared) = (spec.ttl, spec.shared);
        self.call(move |t| {
            let mut spec = ClaimSpec::new(Lend::lend(&path), ttl, Lend::lend(&reason));
            spec.shared = shared;
            spec.anchor = Lend::lend(&anchor);
            t.claim(Lend::lend(&room), &spec)
        })
    }
}

//! Zero trust classification, area: claims, anchors and the work they stand for.
//! How to add a method is in the comment of `zero_trust.rs`.

use super::*;
use crate::gateway::ClaimSpec;

#[rustfmt::skip]
pub(super) const GUARDED: &[(&str, Call)] = &[
    ("claim", |g, w| refused(g.claim(w, "r", &ClaimSpec::new("p", 10, "")))),
    ("process_exited", |g, w| refused(g.process_exited(w, "r", "bob"))),
    ("exited_members", |g, w| refused(g.exited_members(w, "r"))),
    ("first_exit_notices", |g, w| refused(g.first_exit_notices(w, "r", &[1]))),
    ("claim_ttl_for", |g, w| refused(g.claim_ttl_for(w, ("r", "ask:1"), None))),
    ("claims", |g, w| refused(g.claims(w, "r"))),
    ("claim_waiters", |g, w| refused(g.claim_waiters(w, "r"))),
    ("note_overlap", |g, w| {
        refused(g.note_overlap(w, ("r", "h"), 0))
    }),
    ("could_answer", |g, w| refused(g.could_answer(w, "r", "bob", 1))),
    ("cycle_notices", |g, w| refused(g.cycle_notices(w, "r"))),
    ("release", |g, w| refused(g.release(w, "r", "p"))),
    ("release_with_note", |g, w| refused(g.release_with_note(w, ("r", "p"), "n"))),
    ("last_release", |g, w| refused(g.last_release(w, "r", "p"))),
    ("set_status", |g, w| refused(g.set_status(w, "r", "done"))),
    ("anchor_done", |g, w| refused(g.anchor_done(w, "wo:1"))),
    ("github_events", |g, w| refused(g.github_events(w, r#"{"number":1,"state":"closed","repository":{"full_name":"a/b"}}"#))),
    ("reap_anchors", |g, w| refused(g.reap_anchors(w, &NoFactory))),
];

#[rustfmt::skip]
pub(super) const OWN_RECORD: &[(&str, &str)] = &[
    ("note_parent", "the caller's own parent link"),
    ("release_all", "releases only the claims the caller holds"),
    ("passive_claim", "claims a path for the caller itself, only in a room the caller can claim in (the guard is asked quietly, so a refusal skips the room instead of failing the hook), never a sealed room, an ask room or a direct message, and never touches another member's claim (#1401)"),
    ("release_passive_claims", "releases only the claims the caller holds whose reason is the passive one (#1401)"),
];

#[rustfmt::skip]
pub(super) const NO_PRINCIPAL: &[&str] = &[
];

#[rustfmt::skip]
pub(super) const AFTER_END: &[(&str, OwnCall, Option<&str>)] = &[
    ("note_parent", |g, w| g.note_parent(w, Some("lead")), None),
    ("passive_claim", |g, w| g.passive_claim(w, "a.rs").map(|_| ()), None),
    ("release_passive_claims", |g, w| g.release_passive_claims(w).map(|_| ()), Some("frees only the caller's own passive claims, and the end of a session must free what it held even when the credential idled out first, like `release_all` (#1401); refusing would leave them held until their 300 second lease runs out")),
    ("release_all", |g, w| g.release_all(w).map(|_| ()), Some("frees only the caller's own claims, and the end of a session must free what it held even when the credential idled out first (#277); refusing would leave the claims held until their leases run out")),
];

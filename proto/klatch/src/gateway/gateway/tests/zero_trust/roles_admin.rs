//! Zero trust classification, area: roles and the administrative acts.
//! How to add a method is in the comment of `zero_trust.rs`.

use super::*;

#[rustfmt::skip]
pub(super) const GUARDED: &[(&str, Call)] = &[
    ("admin_set_room_grantor", |g, w| refused(g.admin_set_room_grantor(w, "r", "bob", true))),
    ("prune_members", |g, w| refused(g.prune_members(w, 0))),
    ("set_room_lease_grace", |g, w| refused(g.set_room_lease_grace(w, "plain", Some(60)))),
    ("set_room_facts_first", |g, w| refused(g.set_room_facts_first(w, "plain", true))),
    ("set_room_pr_cap", |g, w| refused(g.set_room_pr_cap(w, "plain", Some(2)))),
    // the administrative acts
    // admin_close_room closes room "r": a closed room refuses before the guard is asked, so this area runs last in
    // the order of `zero_trust.rs` and this call stays at the head of the closing ones
    ("admin_close_room", |g, w| refused(g.admin_close_room(w, "r", true))),
    ("admin_pause", |g, w| refused(g.admin_pause(w, true))),
    ("admin_remove_member", |g, w| refused(g.admin_remove_member(w, "r", "bob"))),
    ("admin_release_claim", |g, w| refused(g.admin_release_claim(w, "r", "a.rs"))),
    ("admin_close_ask", |g, w| refused(g.admin_close_ask(w, "r", 1))),
    ("admin_directive", |g, w| refused(g.admin_directive(w, "r", "stop"))),
    ("admin_allow_member", |g, w| refused(g.admin_allow_member(w, "r", "bob"))),
    ("admin_audit", |g, w| refused(g.admin_audit(w, 5))),
    ("admin_audit_page", |g, w| refused(g.admin_audit_page(w, 5, None))),
    ("admin_run_create", |g, w| refused(g.admin_run_create(w, "a"))),
    ("admin_run_end", |g, w| refused(g.admin_run_end(w, "a", None))),
    ("admin_runs", |g, w| refused(g.admin_runs(w))),
    ("admin_note", |g, w| refused(g.admin_note(w, ("key-test", "x"), "y"))),
    // the keystore family's gate (#1233): asked before the act touches the key or the store file
    ("admin_authorize", |g, w| refused(g.admin_authorize(w, "backup", ""))),
    // found by the directory scan (#161): these files were not in the hand-kept list before
    ("admin_set_librarian", |g, w| refused(g.admin_set_librarian(w, "bob", true))),
    ("admin_set_reviewer", |g, w| refused(g.admin_set_reviewer(w, "bob", true))),
    ("admin_set_facilitator", |g, w| refused(g.admin_set_facilitator(w, "bob", true))),
    ("admin_set_integrator", |g, w| refused(g.admin_set_integrator(w, "bob", true))),
    ("admin_set_ssh_key", |g, w| refused(g.admin_set_ssh_key(w, "laptop", "bob", true))),
    ("admin_set_admin_agent", |g, w| refused(g.admin_set_admin_agent(w, "bob", true))),
    ("admin_set_room_creation_granted", |g, w| refused(g.admin_set_room_creation_granted(w, true))),
    ("admin_grant_room_capability", |g, w| refused(g.admin_grant_room_capability(w, "bob", true))),
];

#[rustfmt::skip]
pub(super) const OWN_RECORD: &[(&str, &str)] = &[
    ("room_grantor", "a policy lookup that takes no principal and returns one member name for a room (#893); the decision to grant reads it inside `grant_room_clearance`, which is GUARDED"),
    ("note_member_mode", "the caller's own permission mode, a short word with no content"),
    ("bind_session", "the caller's own harness session id, checked as a plain id and refused when another member holds it (#3185)"),
    ("room_lease_grace", "a policy lookup that takes no principal: the lease grace the owner of a room set for it (#3187)"),
    ("room_facts_first", "a policy lookup that takes no principal: whether the owner of a room opted it into facts-first briefings (#3057)"),
    ("scope_of", "the caller's own scope"),
    ("my_role", "the caller's own role, one fixed word (#1090)"),
    ("set_scope", "the caller's own scope"),
    ("set_kind", "the caller's own kind, display only"),
    ("kind_of", "the caller's own kind"),
    ("rooms", "the rooms the caller joined"),
    ("self_stats", "the caller's own numbers: no argument names a member, each room is read through the guarded `board`, `claims`, `room_stats`, `who` and `history`, and only its own hook runs (#3066)"),
    ("role_of", "a policy lookup the gateway uses on every call; takes no principal"),
    ("is_admin_agent", "a role lookup; takes no principal"),
    ("is_librarian", "a role lookup; takes no principal"),
    ("is_facilitator", "a role lookup; takes no principal"),
    ("can_create_rooms", "a policy lookup `check_room_capability` uses on every call; takes no principal"),
];

#[rustfmt::skip]
pub(super) const NO_PRINCIPAL: &[&str] = &[
    "room_grantor",
    "role_of",
    "is_admin_agent",
    "is_librarian",
    "is_facilitator",
    "can_create_rooms",
    "room_lease_grace",
    "room_facts_first",
];

#[rustfmt::skip]
pub(super) const AFTER_END: &[(&str, OwnCall, Option<&str>)] = &[
    ("note_member_mode", |g, w| g.note_member_mode(w, "default"), None),
    ("bind_session", |g, w| g.bind_session(w, "sess-1"), None),
    ("set_scope", |g, w| g.set_scope(w, "repo"), None),
    ("scope_of", |g, w| g.scope_of(w).map(|_| ()), None),
    ("my_role", |g, w| g.my_role(w).map(|_| ()), None),
    ("set_kind", |g, w| g.set_kind(w, Some(crate::domain::MemberKind::Bot)), None),
    ("kind_of", |g, w| g.kind_of(w).map(|_| ()), None),
    ("rooms", |g, w| g.rooms(w).map(|_| ()), None),
    ("self_stats", |g, w| g.self_stats(w, Some("r")).map(|_| ()), None),
];

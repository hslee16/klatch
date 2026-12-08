//! A session is bound to the credential it proved (#2344). A reissue writes the new credential on the same member row, so
//! a check by member name alone would let a session of the old token pass again once the human issued a new one. Every
//! way the old credential can end (an admin revoke, the worker's own session end, expiry) is followed here by a reissue.

use super::*;
use crate::gateway::{ClaimSpec, HistoryRange};

fn last_ten() -> HistoryRange {
    HistoryRange {
        since: None,
        last: Some(10),
    }
}

fn spec() -> CredentialSpec<'static> {
    CredentialSpec {
        member: "w-1",
        clearance: "internal",
        ttl: 600,
        max_life: None,
        parent: None,
    }
}

#[derive(Clone, Copy, Debug)]
enum Ending {
    SessionEnd,
    AdminRevoke,
    Expiry,
}

const ENDINGS: [Ending; 3] = [Ending::SessionEnd, Ending::AdminRevoke, Ending::Expiry];

struct Reissued {
    g: Gateway<SpyStore>,
    t: Rc<std::cell::Cell<i64>>,
    old: Principal,
    new: Principal,
}

/// A principal of a first credential that ended `how`, and one of the credential issued after it. Nothing was asked of
/// the gateway in between, as for an idle session. With `same_second` the clock does not move, so the two credentials
/// differ in nothing but the token.
fn reissued_at(how: Ending, same_second: bool) -> Reissued {
    let (g, t) = timed();
    let first = g.admin_issue_credential(&admin(), &spec()).unwrap();
    let old = g.verify_credential("w-1", &first).unwrap();
    g.join(&old, "r").unwrap();
    if !same_second {
        t.set(t.get() + 1);
    }
    match how {
        Ending::SessionEnd => assert!(g.end_credential(&old).unwrap()),
        Ending::AdminRevoke => g.admin_revoke_credential(&admin(), "w-1").unwrap(),
        Ending::Expiry => t.set(t.get() + 601),
    }
    let second = g.admin_issue_credential(&admin(), &spec()).unwrap();
    let new = g.verify_credential("w-1", &second).unwrap();
    Reissued { g, t, old, new }
}

fn reissued(how: Ending) -> Reissued {
    reissued_at(how, false)
}

#[test]
fn a_session_of_a_replaced_credential_is_refused_by_every_guarded_operation() {
    for how in ENDINGS {
        let Reissued { g, old, new, .. } = reissued(how);
        assert_eq!(
            rule_of(g.post(&old, "r", "from the old session").unwrap_err()),
            "credential",
            "post after {how:?}"
        );
        assert_eq!(
            rule_of(g.history(&old, "r", last_ten()).unwrap_err()),
            "credential",
            "history after {how:?}"
        );
        assert!(is_refused(g.join(&old, "other")), "join after {how:?}");
        // the session of the new credential works
        g.post(&new, "r", "from the new session").unwrap();
        assert_eq!(
            g.history(&new, "r", last_ten()).unwrap().messages.len(),
            1,
            "{how:?}"
        );
    }
}

#[test]
fn a_reissue_in_the_same_second_still_replaces_the_credential() {
    let Reissued { g, old, .. } = reissued_at(Ending::AdminRevoke, true);
    assert!(is_refused(g.post(&old, "r", "hello")));
}

#[test]
fn a_request_of_a_replaced_session_renews_nothing_of_the_new_credential() {
    let Reissued { g, t, old, .. } = reissued(Ending::AdminRevoke);
    let before = g.store.credential("w-1").unwrap().unwrap().expires;
    t.set(t.get() + 300);
    assert!(is_refused(g.post(&old, "r", "hello")));
    assert!(is_refused(g.sign_of_life(&old)));
    assert!(is_refused(g.record_hook_run(&old, "Stop", 0)));
    assert_eq!(g.store.credential("w-1").unwrap().unwrap().expires, before);
}

#[test]
fn the_own_record_methods_refuse_a_replaced_credential() {
    for how in ENDINGS {
        let Reissued { g, old, new, .. } = reissued(how);
        assert!(is_refused(g.rooms(&old)), "rooms after {how:?}");
        assert!(is_refused(g.my_role(&old)), "my_role after {how:?}");
        assert!(is_refused(g.set_scope(&old, "repo")), "set_scope {how:?}");
        assert!(
            is_refused(g.note_session(&old, "s")),
            "note_session {how:?}"
        );
        g.rooms(&new).unwrap();
    }
}

#[test]
fn the_end_of_a_replaced_session_does_not_touch_what_the_new_one_holds() {
    for how in ENDINGS {
        let Reissued { g, old, new, .. } = reissued(how);
        g.claim(&new, "r", &ClaimSpec::new("p", 300, "")).unwrap();
        // the three acts a session end may make after its own credential ended are keyed by the member name
        assert!(is_refused(g.release_all(&old)), "release_all {how:?}");
        assert!(
            is_refused(g.release_passive_claims(&old)),
            "release_passive_claims {how:?}"
        );
        assert!(
            is_refused(g.record_hook_run(&old, "SessionEnd", 0)),
            "record SessionEnd {how:?}"
        );
        assert!(!g.end_credential(&old).unwrap(), "end_credential {how:?}");
        assert_eq!(g.claims(&admin(), "r").unwrap().len(), 1, "{how:?}");
        g.post(&new, "r", "still live").unwrap();
    }
}

#[test]
fn a_renewal_keeps_the_binding_of_the_session_that_proved_the_token() {
    let (g, t) = timed();
    let token = g.admin_issue_credential(&admin(), &spec()).unwrap();
    let who = g.verify_credential("w-1", &token).unwrap();
    g.join(&who, "r").unwrap();
    for i in 0..4 {
        t.set(t.get() + 400);
        g.post(&who, "r", &format!("m{i}")).unwrap();
    }
}

#[test]
fn a_principal_that_proved_no_token_is_judged_by_the_member_row_as_before() {
    // an ssh forced key, for one: it proved its key mapping, not a credential, so a reissue changes nothing for it
    let Reissued { g, .. } = reissued(Ending::AdminRevoke);
    let peer = Principal::verified("w-1");
    g.post(&peer, "r", "by key").unwrap();
    g.admin_revoke_credential(&admin(), "w-1").unwrap();
    assert!(is_refused(g.post(&peer, "r", "after a revoke")));
}

#[test]
fn a_bound_principal_never_prints_what_it_proved() {
    let (g, _) = timed();
    let token = g.admin_issue_credential(&admin(), &spec()).unwrap();
    let who = g.verify_credential("w-1", &token).unwrap();
    let text = format!("{who:?}");
    let hash = format!("{:?}", token.hash());
    assert!(!text.contains(hash.trim_matches(['[', ']'])), "{text}");
}

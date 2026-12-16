//! Issued credentials (#121, #120, #161): a launcher gets a token for a worker; the token proves the member, expires
//! and can be revoked; a verified message means the sender held a live credential.

use super::*;
use crate::domain::Attribution;

fn spec(member: &str) -> CredentialSpec<'_> {
    CredentialSpec {
        member,
        clearance: "internal",
        ttl: 600,
        max_life: None,
        parent: Some("lead"),
    }
}

#[test]
fn an_issued_token_proves_its_member_as_a_verified_principal_with_the_clearance_it_carries() {
    let g = open();
    let token = g.admin_issue_credential(&admin(), &spec("w-1")).unwrap();
    let who = g.verify_credential("w-1", &token).unwrap();
    assert_eq!(
        (who.member.as_str(), who.attribution),
        ("w-1", Attribution::Verified)
    );
    assert_eq!(g.clearance_of("w-1").unwrap(), "internal");
    assert_eq!(g.store.parent_of("w-1").unwrap().as_deref(), Some("lead"));
}

#[test]
fn a_message_from_a_verified_principal_is_stored_as_verified() {
    let g = open();
    let token = g.admin_issue_credential(&admin(), &spec("w-1")).unwrap();
    let who = g.verify_credential("w-1", &token).unwrap();
    g.post(&who, "r", "from a worker").unwrap();
    g.post(&bob(), "r", "from a typed name").unwrap();
    let m = g.tail(&alice(), "r", (0, 10)).unwrap();
    assert_eq!(m[0].attribution, Attribution::Verified);
    assert_eq!(m[1].attribution, Attribution::Unattributed);
}

#[test]
fn the_audit_records_the_issue_with_the_parent_and_never_the_token() {
    let g = open();
    let token = g.admin_issue_credential(&admin(), &spec("w-1")).unwrap();
    let audit = g.admin_audit(&admin(), 5).unwrap();
    let row = audit
        .iter()
        .find(|a| a.action == "issue-credential")
        .expect("no audit row");
    assert!(
        row.target == "w-1" && row.detail.contains("lead") && row.detail.contains("internal"),
        "{row:?}"
    );
    let text = token.to_text();
    assert!(
        audit
            .iter()
            .all(|a| !a.detail.contains(text.as_str()) && !a.target.contains(text.as_str()))
    );
}

#[test]
fn a_wrong_token_an_unknown_member_a_revoked_and_an_expired_credential_are_all_refused() {
    let (g, t) = timed();
    let token = g.admin_issue_credential(&admin(), &spec("w-1")).unwrap();
    let other = crate::keys::Token::generate().unwrap();
    assert_eq!(
        rule_of(g.verify_credential("w-1", &other).unwrap_err()),
        "credential"
    );
    assert_eq!(
        rule_of(g.verify_credential("ghost", &token).unwrap_err()),
        "credential"
    );
    // a token cannot be used for another member
    g.admin_issue_credential(&admin(), &spec("w-2")).unwrap();
    assert_eq!(
        rule_of(g.verify_credential("w-2", &token).unwrap_err()),
        "credential"
    );
    // expiry
    t.set(t.get() + 601);
    let e = g.verify_credential("w-1", &token).unwrap_err().to_string();
    assert!(e.contains("expired"), "{e}");
    // revocation
    let fresh = g.admin_issue_credential(&admin(), &spec("w-1")).unwrap();
    g.verify_credential("w-1", &fresh).unwrap();
    g.admin_revoke_credential(&admin(), "w-1").unwrap();
    assert!(
        g.verify_credential("w-1", &fresh)
            .unwrap_err()
            .to_string()
            .contains("revoked")
    );
}

#[test]
fn reissuing_replaces_the_credential_and_the_old_token_stops_working() {
    let (g, t) = timed();
    let old = g.admin_issue_credential(&admin(), &spec("w-1")).unwrap();
    assert!(
        is_invalid(g.admin_issue_credential(&admin(), &spec("w-1"))),
        "a live credential was replaced"
    );
    g.admin_revoke_credential(&admin(), "w-1").unwrap();
    t.set(t.get() + 1);
    let new = g.admin_issue_credential(&admin(), &spec("w-1")).unwrap();
    assert!(g.verify_credential("w-1", &old).is_err());
    g.verify_credential("w-1", &new).unwrap();
}

#[test]
fn the_clearance_cannot_pass_the_agent_cap_nor_the_lifetime_the_limit() {
    let g = open();
    let mut s = spec("w-1");
    s.clearance = "secret";
    assert_eq!(
        rule_of(g.admin_issue_credential(&admin(), &s).unwrap_err()),
        "agent-cap"
    );
    for ttl in [0, -5, 31 * 24 * 3600] {
        let mut s = spec("w-1");
        s.ttl = ttl;
        assert!(
            is_invalid(g.admin_issue_credential(&admin(), &s)),
            "ttl {ttl}"
        );
    }
    let mut s = spec("w-1");
    s.clearance = "no-such-label";
    assert!(is_invalid(g.admin_issue_credential(&admin(), &s)));
}

#[test]
fn names_that_would_impersonate_the_system_or_the_launcher_are_refused() {
    let g = open();
    for bad in ["bad name", "", "admin", "canary"] {
        assert!(
            is_invalid(g.admin_issue_credential(&admin(), &spec(bad))),
            "{bad:?}"
        );
    }
    let mut s = spec("w-1");
    s.parent = Some("w-1");
    assert!(
        is_invalid(g.admin_issue_credential(&admin(), &s)),
        "a worker is its own parent"
    );
    s.parent = Some("bad parent");
    assert!(is_invalid(g.admin_issue_credential(&admin(), &s)));
}

#[test]
fn a_failed_verification_is_in_the_refusal_record_and_never_holds_the_token() {
    let g = open();
    let token = g.admin_issue_credential(&admin(), &spec("w-1")).unwrap();
    let other = crate::keys::Token::generate().unwrap();
    let _ = g.verify_credential("w-1", &other);
    let refusals = g.admin_refusals(&admin(), 5).unwrap();
    assert!(
        refusals
            .iter()
            .any(|r| r.rule == "credential" && r.member == "w-1"),
        "{refusals:?}"
    );
    let all = format!("{refusals:?}");
    assert!(!all.contains(other.to_text().as_str()) && !all.contains(token.to_text().as_str()));
}

#[test]
fn a_worker_cannot_enter_a_room_above_the_clearance_its_credential_carries() {
    let g = open();
    g.admin_set_room_label(&admin(), "vault", "private")
        .unwrap();
    let token = g.admin_issue_credential(&admin(), &spec("w-1")).unwrap();
    let who = g.verify_credential("w-1", &token).unwrap();
    assert!(is_refused(g.join(&who, "vault")));
    g.join(&who, "open-room").unwrap();
}

#[test]
fn credentials_are_listed_without_their_hashes_and_say_their_state() {
    let (g, t) = timed();
    g.admin_issue_credential(&admin(), &spec("w-1")).unwrap();
    g.admin_issue_credential(&admin(), &spec("w-2")).unwrap();
    g.admin_revoke_credential(&admin(), "w-2").unwrap();
    t.set(t.get() + 700);
    let list = g.admin_credentials(&admin()).unwrap();
    let state = |m: &str| list.iter().find(|c| c.member == m).unwrap().state;
    assert_eq!((state("w-1"), state("w-2")), ("expired", "revoked"));
    assert!(g.admin_revoke_credential(&admin(), "nobody").is_err());
}

#[test]
fn a_worker_ending_its_own_session_revokes_its_credential_and_nobody_elses() {
    let g = open();
    let t1 = g.admin_issue_credential(&admin(), &spec("w-1")).unwrap();
    let t2 = g.admin_issue_credential(&admin(), &spec("w-2")).unwrap();
    let w1 = g.verify_credential("w-1", &t1).unwrap();
    assert!(g.end_credential(&w1).unwrap());
    assert!(
        g.verify_credential("w-1", &t1)
            .unwrap_err()
            .to_string()
            .contains("revoked")
    );
    g.verify_credential("w-2", &t2).unwrap();
    assert!(
        !g.end_credential(&w1).unwrap(),
        "a second end revoked something"
    );
    let audit = g.admin_audit(&admin(), 10).unwrap();
    assert!(
        audit
            .iter()
            .any(|a| a.action == "end-credential" && a.target == "w-1"),
        "{audit:?}"
    );
}

#[test]
fn a_member_with_no_credential_ends_nothing_and_a_typed_name_cannot_end_a_workers() {
    let g = open();
    let token = g.admin_issue_credential(&admin(), &spec("w-1")).unwrap();
    // a typed name is unattributed: it must not be able to revoke the worker it names
    assert!(!g.end_credential(&Principal::unattributed("w-1")).unwrap());
    g.verify_credential("w-1", &token).unwrap();
    assert!(!g.end_credential(&alice()).unwrap());
}

/// What every operation a verified principal makes does (#161, R35): the credential behind it is looked at again, not
/// only when the process started, so a session that outlives its credential stops at the next request.
#[test]
fn a_verified_principal_is_refused_on_the_next_request_once_its_credential_expires() {
    let (g, t) = timed();
    // capped at its idle timeout so the use below cannot renew it past the lifetime under test
    let capped = CredentialSpec {
        max_life: Some(600),
        ..spec("w-1")
    };
    let token = g.admin_issue_credential(&admin(), &capped).unwrap();
    let who = g.verify_credential("w-1", &token).unwrap();
    g.join(&who, "r").unwrap();
    g.post(&who, "r", "while live").unwrap();
    // the last second of the lifetime still works, the first second after it does not
    t.set(t.get() + 599);
    g.post(&who, "r", "last second").unwrap();
    t.set(t.get() + 1);
    let calls: [(&str, bool); 6] = [
        ("post", is_refused(g.post(&who, "r", "after"))),
        ("read", is_refused(g.read(&who, "r", true))),
        ("tail", is_refused(g.tail(&who, "r", (0, 10)))),
        ("who", is_refused(g.who(&who, "r"))),
        ("claims", is_refused(g.claims(&who, "r"))),
        ("join", is_refused(g.join(&who, "other"))),
    ];
    all_true(&calls, "was not refused after the credential expired");
    let e = g.post(&who, "r", "again").unwrap_err();
    assert_eq!(rule_of(e), "credential");
}

#[test]
fn a_verified_principal_is_refused_on_the_next_request_once_its_credential_is_revoked() {
    let (g, t) = timed();
    let token = g.admin_issue_credential(&admin(), &spec("w-1")).unwrap();
    let who = g.verify_credential("w-1", &token).unwrap();
    g.join(&who, "r").unwrap();
    g.admin_revoke_credential(&admin(), "w-1").unwrap();
    t.set(t.get() + 1);
    assert_eq!(rule_of(g.post(&who, "r", "x").unwrap_err()), "credential");
    assert_eq!(rule_of(g.read(&who, "r", true).unwrap_err()), "credential");
}

#[test]
fn the_per_request_check_leaves_other_principals_alone() {
    let (g, t) = timed();
    let token = g.admin_issue_credential(&admin(), &spec("w-1")).unwrap();
    let _ = g.verify_credential("w-1", &token).unwrap();
    t.set(t.get() + 700);
    // a verified principal proven some other way (no credential record) is not touched by it
    let other = Principal::verified("peer-1");
    g.join(&other, "r").unwrap();
    g.post(&other, "r", "fine").unwrap();
    // a typed name is unattributed and was never proven by the credential, so the credential says nothing about it
    g.post(&Principal::unattributed("w-1"), "r", "typed")
        .unwrap();
}

#[test]
fn a_refused_expiry_is_recorded_under_the_credential_rule_which_the_breaker_does_not_count() {
    let (g, t) = timed();
    let token = g.admin_issue_credential(&admin(), &spec("w-1")).unwrap();
    let who = g.verify_credential("w-1", &token).unwrap();
    g.join(&who, "r").unwrap();
    t.set(t.get() + 601);
    for _ in 0..8 {
        assert!(is_refused(g.post(&who, "r", "x")));
        t.set(t.get() + 1);
    }
    let refusals = g.admin_refusals(&admin(), 20).unwrap();
    assert!(
        refusals
            .iter()
            .any(|r| r.rule == "credential" && r.member == "w-1"),
        "{refusals:?}"
    );
    // the breaker did not trip: a fresh credential for the same member works at once
    g.admin_revoke_credential(&admin(), "w-1").ok();
    let fresh = g.admin_issue_credential(&admin(), &spec("w-1"));
    assert!(fresh.is_ok(), "{fresh:?}");
}

/// #2255: an unauthenticated loopback client can send any text as the member name with a well formed token header.
/// Each such call is a refusal, and the record of refusals does not grow without bound nor keep the text whole.
#[test]
fn a_flood_of_credential_failures_for_made_up_member_names_keeps_a_bounded_record_of_clipped_text()
{
    let (g, t) = timed();
    let token = crate::keys::Token::generate().unwrap();
    let long = format!("{}\u{202e}", "n".repeat(5_000));
    for i in 0..1_300 {
        let name = format!("{long}{i}");
        assert_eq!(
            rule_of(g.verify_credential(&name, &token).unwrap_err()),
            "credential"
        );
    }
    // the count of what the minute left out is written when the next minute's first failure arrives (#2858, R9)
    t.set(t.get() + 60);
    let _ = g.verify_credential("late", &token);
    let rows = g.admin_refusals(&admin(), 100_000).unwrap();
    assert!(rows.len() <= 1_000, "{} rows kept", rows.len());
    assert!(rows.iter().all(|r| r.member.chars().count() <= 80));
    let log = g.admin_audit(&admin(), 1_000).unwrap();
    assert!(
        log.iter()
            .any(|a| a.action == "credential-refusals-throttled"
                && a.detail.ends_with("refusals not recorded")),
        "the flood is counted in the audit"
    );
}

#[test]
fn an_issue_for_a_bundle_records_its_form_in_the_audit() {
    use crate::domain::bundle_form::BundleForm;
    for form in [BundleForm::Keyed, BundleForm::Keyless] {
        let g = open();
        g.admin_issue_credential_for_bundle(&admin(), &spec("w-1"), None, form)
            .unwrap();
        let audit = g.admin_audit(&admin(), 5).unwrap();
        let row = audit
            .iter()
            .find(|a| a.action == "issue-credential")
            .expect("no audit row");
        assert_eq!(BundleForm::from_detail(&row.detail), Some(form), "{row:?}");
    }
}

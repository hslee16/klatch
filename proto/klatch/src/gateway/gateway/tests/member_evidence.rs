//! #1410: the evidence level of each member (unverified, evidenced, credentialed) is shown by `who` and on the
//! board. It is derived from what klatch already holds (a session record, an issued credential), added no new
//! collection, and is display only: it changes no rule and grants nothing.

use super::*;
use crate::domain::EvidenceLevel;

fn spec(member: &str) -> CredentialSpec<'_> {
    CredentialSpec {
        member,
        clearance: "internal",
        ttl: 600,
        max_life: None,
        parent: None,
    }
}

fn in_who(g: &Gateway<SpyStore>, name: &str) -> EvidenceLevel {
    g.who(&alice(), "lobby")
        .unwrap()
        .into_iter()
        .find(|m| m.name == name)
        .unwrap()
        .evidence
}

fn on_board(g: &Gateway<SpyStore>, name: &str) -> EvidenceLevel {
    g.board(&alice(), "lobby")
        .unwrap()
        .members
        .into_iter()
        .find(|m| m.name == name)
        .unwrap()
        .evidence
}

fn lobby() -> Gateway<SpyStore> {
    let g = open();
    g.join(&alice(), "lobby").unwrap();
    g.join(&bob(), "lobby").unwrap();
    g
}

#[test]
fn a_member_with_no_evidence_is_unverified() {
    let g = lobby();
    assert_eq!(in_who(&g, "bob"), EvidenceLevel::Unverified);
    assert_eq!(on_board(&g, "bob"), EvidenceLevel::Unverified);
}

#[test]
fn a_member_with_a_session_record_is_evidenced() {
    let g = lobby();
    g.note_session(&bob(), "sess-bob-1").unwrap();
    assert_eq!(in_who(&g, "bob"), EvidenceLevel::Evidenced);
    assert_eq!(on_board(&g, "bob"), EvidenceLevel::Evidenced);
    assert_eq!(in_who(&g, "alice"), EvidenceLevel::Unverified);
}

#[test]
fn a_member_with_a_live_credential_is_credentialed_even_with_a_session_record() {
    let g = lobby();
    g.admin_issue_credential(&admin(), &spec("bob")).unwrap();
    assert_eq!(in_who(&g, "bob"), EvidenceLevel::Credentialed);
    g.note_session(&bob(), "sess-bob-1").unwrap();
    assert_eq!(in_who(&g, "bob"), EvidenceLevel::Credentialed);
    assert_eq!(on_board(&g, "bob"), EvidenceLevel::Credentialed);
}

#[test]
fn a_revoked_credential_no_longer_counts() {
    let g = lobby();
    g.admin_issue_credential(&admin(), &spec("bob")).unwrap();
    g.admin_revoke_credential(&admin(), "bob").unwrap();
    assert_eq!(in_who(&g, "bob"), EvidenceLevel::Unverified);
    g.note_session(&bob(), "sess-bob-1").unwrap();
    assert_eq!(in_who(&g, "bob"), EvidenceLevel::Evidenced);
}

#[test]
fn the_level_changes_nothing_a_member_may_do() {
    let g = lobby();
    // an unverified member posts, claims and asks as before; the level is read by nothing but the display
    g.post(&bob(), "lobby", "seeking: a helper").unwrap();
    g.claim(&bob(), "lobby", &ClaimSpec::new("p", 10, "work"))
        .unwrap();
    g.note_session(&bob(), "sess-bob-1").unwrap();
    g.post(&bob(), "lobby", "still posting").unwrap();
}

#[test]
fn a_session_known_to_have_ended_is_no_longer_evidence() {
    let g = lobby();
    g.note_session(&bob(), "sess-bob-1").unwrap();
    g.set_status(&bob(), "lobby", crate::domain::SESSION_END_STATUS)
        .unwrap();
    assert_eq!(in_who(&g, "bob"), EvidenceLevel::Unverified);
    assert_eq!(on_board(&g, "bob"), EvidenceLevel::Unverified);
    // the member is back: posting clears done
    g.post(&bob(), "lobby", "back again").unwrap();
    assert_eq!(in_who(&g, "bob"), EvidenceLevel::Evidenced);
}

#[test]
fn an_ended_session_leaves_a_live_credential_as_it_was() {
    let g = lobby();
    g.admin_issue_credential(&admin(), &spec("bob")).unwrap();
    g.set_status(&bob(), "lobby", crate::domain::SESSION_END_STATUS)
        .unwrap();
    assert_eq!(in_who(&g, "bob"), EvidenceLevel::Credentialed);
}

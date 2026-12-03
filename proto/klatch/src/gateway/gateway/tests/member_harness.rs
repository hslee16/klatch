//! #1561 item 2: `who` and the board show the harness of a member, computed at read time from the registry record
//! of the member's session. Display only: it adds no column, grants nothing, and a member with no record shows none.

use super::*;
use crate::gateway::HarnessRecords;

/// A made-up registry: the harness it holds a record of for one session id.
struct Fake(&'static str, &'static str);

impl HarnessRecords for Fake {
    fn harness_of(&self, session: &str) -> Option<&'static str> {
        (session == self.0).then_some(self.1)
    }
}

fn lobby(records: Option<Fake>) -> Gateway<SpyStore> {
    let mut g = open();
    if let Some(r) = records {
        g = g.with_harness_records(r);
    }
    g.join(&alice(), "lobby").unwrap();
    g.join(&bob(), "lobby").unwrap();
    g
}

fn in_who(g: &Gateway<SpyStore>, name: &str) -> Option<String> {
    g.who(&alice(), "lobby")
        .unwrap()
        .into_iter()
        .find(|m| m.name == name)
        .unwrap()
        .harness_shown
}

fn on_board(g: &Gateway<SpyStore>, name: &str) -> Option<String> {
    g.board(&alice(), "lobby")
        .unwrap()
        .members
        .into_iter()
        .find(|m| m.name == name)
        .unwrap()
        .harness_shown
}

#[test]
fn a_member_whose_session_has_a_record_shows_its_harness() {
    let g = lobby(Some(Fake("sess-bob-1", "claude-code")));
    g.note_session(&bob(), "sess-bob-1").unwrap();
    assert_eq!(in_who(&g, "bob").as_deref(), Some("claude-code"));
    assert_eq!(on_board(&g, "bob").as_deref(), Some("claude-code"));
}

#[test]
fn the_harness_is_the_one_of_the_members_own_session() {
    let g = lobby(Some(Fake("sess-bob-1", "codex")));
    g.note_session(&bob(), "sess-bob-1").unwrap();
    g.note_session(&alice(), "sess-alice-1").unwrap();
    assert_eq!(in_who(&g, "bob").as_deref(), Some("codex"));
    assert_eq!(in_who(&g, "alice"), None, "alice's session has no record");
    assert_eq!(on_board(&g, "alice"), None);
}

#[test]
fn a_member_with_no_session_shows_none() {
    let g = lobby(Some(Fake("sess-bob-1", "codex")));
    assert_eq!(in_who(&g, "bob"), None);
    assert_eq!(on_board(&g, "bob"), None);
}

#[test]
fn a_gateway_with_no_record_source_shows_none() {
    let g = lobby(None);
    g.note_session(&bob(), "sess-bob-1").unwrap();
    assert_eq!(in_who(&g, "bob"), None);
    assert_eq!(on_board(&g, "bob"), None);
}

#[test]
fn the_harness_changes_nothing_a_member_may_do_and_is_not_the_evidence_level() {
    let g = lobby(Some(Fake("sess-bob-1", "codex")));
    g.note_session(&bob(), "sess-bob-1").unwrap();
    g.post(&bob(), "lobby", "seeking: a helper").unwrap();
    g.claim(&bob(), "lobby", &ClaimSpec::new("p", 10, "work"))
        .unwrap();
    let bob_info = g
        .who(&alice(), "lobby")
        .unwrap()
        .into_iter()
        .find(|m| m.name == "bob")
        .unwrap();
    // a record shown as a harness is not a credential: the level stays what the session record alone gives
    assert_eq!(bob_info.evidence, crate::domain::EvidenceLevel::Evidenced);
}

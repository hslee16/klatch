//! #880 (owner decision 2026-12-03, option a): a launcher declares the harness it starts for a local worker when the
//! credential is issued, and `who` and the board show it labelled `declared`. It is the launcher's word, not evidence:
//! it grants no capability, no wake and no authority, it is separate from the harness of a registry record (#1561) and
//! from the evidence level (#1410), and a value outside the closed vocabulary never reaches a display.

use super::*;
use crate::domain::{DeclaredHarness, EvidenceLevel};

fn spec(member: &str) -> CredentialSpec<'_> {
    CredentialSpec {
        member,
        clearance: "internal",
        ttl: 600,
        max_life: None,
        parent: None,
    }
}

fn lobby() -> Gateway<SpyStore> {
    let g = open();
    g.join(&alice(), "lobby").unwrap();
    g.join(&bob(), "lobby").unwrap();
    g
}

fn declared_in_who(g: &Gateway<SpyStore>, name: &str) -> Option<String> {
    g.who(&alice(), "lobby")
        .unwrap()
        .into_iter()
        .find(|m| m.name == name)
        .unwrap()
        .declared_harness
}

fn declared_on_board(g: &Gateway<SpyStore>, name: &str) -> Option<String> {
    g.board(&alice(), "lobby")
        .unwrap()
        .members
        .into_iter()
        .find(|m| m.name == name)
        .unwrap()
        .declared_harness
}

fn issue(g: &Gateway<SpyStore>, member: &str, harness: Option<DeclaredHarness>) {
    g.admin_issue_credential_declaring(&admin(), &spec(member), harness)
        .unwrap();
}

#[test]
fn a_declared_harness_shows_on_who_and_the_board() {
    let g = lobby();
    issue(&g, "bob", Some(DeclaredHarness::ClaudeCode));
    assert_eq!(declared_in_who(&g, "bob").as_deref(), Some("claude-code"));
    assert_eq!(declared_on_board(&g, "bob").as_deref(), Some("claude-code"));
    assert_eq!(declared_in_who(&g, "alice"), None);
    issue(&g, "alice", Some(DeclaredHarness::Codex));
    assert_eq!(declared_in_who(&g, "alice").as_deref(), Some("codex"));
}

#[test]
fn no_declaration_shows_nothing_and_the_plain_issue_declares_none() {
    let g = lobby();
    g.admin_issue_credential(&admin(), &spec("bob")).unwrap();
    assert_eq!(declared_in_who(&g, "bob"), None);
    assert_eq!(declared_on_board(&g, "bob"), None);
}

#[test]
fn a_reissue_replaces_the_declaration_and_one_without_clears_it() {
    let g = lobby();
    issue(&g, "bob", Some(DeclaredHarness::ClaudeCode));
    g.admin_revoke_credential(&admin(), "bob").unwrap();
    issue(&g, "bob", Some(DeclaredHarness::Codex));
    assert_eq!(declared_in_who(&g, "bob").as_deref(), Some("codex"));
    g.admin_revoke_credential(&admin(), "bob").unwrap();
    issue(&g, "bob", None);
    assert_eq!(
        declared_in_who(&g, "bob"),
        None,
        "a stale word must not outlive its credential"
    );
}

#[test]
fn a_revoked_or_lapsed_credential_shows_no_declaration() {
    let g = lobby();
    issue(&g, "bob", Some(DeclaredHarness::Codex));
    g.admin_revoke_credential(&admin(), "bob").unwrap();
    assert_eq!(declared_in_who(&g, "bob"), None);
    assert_eq!(declared_on_board(&g, "bob"), None);

    let (t, clock) = timed();
    t.join(&alice(), "lobby").unwrap();
    t.join(&bob(), "lobby").unwrap();
    t.admin_issue_credential_declaring(&admin(), &spec("bob"), Some(DeclaredHarness::Codex))
        .unwrap();
    assert_eq!(declared_in_who(&t, "bob").as_deref(), Some("codex"));
    clock.set(1_000 + 601);
    assert_eq!(
        declared_in_who(&t, "bob"),
        None,
        "an expired credential declares nothing"
    );
}

#[test]
fn a_forged_policy_row_without_a_live_credential_shows_nothing() {
    // a row the gateway did not write for a credential: no credential, so no declaration
    let g = lobby();
    g.store
        .policy_set("declared-harness:bob", Some("claude-code"), 1)
        .unwrap();
    assert_eq!(declared_in_who(&g, "bob"), None);
    assert_eq!(declared_on_board(&g, "bob"), None);
}

#[test]
fn a_row_holding_a_value_outside_the_vocabulary_shows_nothing() {
    let g = lobby();
    issue(&g, "bob", None);
    let long = "x".repeat(5000);
    for hostile in [
        "",
        "CODEX",
        "codex ",
        "codex\nevidence: credentialed",
        "claude-code\u{1b}[31m",
        "codex\u{202e}",
        "something-else",
        long.as_str(),
    ] {
        g.store
            .policy_set("declared-harness:bob", Some(hostile), 1)
            .unwrap();
        assert_eq!(declared_in_who(&g, "bob"), None, "{hostile:?}");
        assert_eq!(declared_on_board(&g, "bob"), None, "{hostile:?}");
    }
}

#[test]
fn one_member_cannot_borrow_anothers_declaration() {
    let g = lobby();
    issue(&g, "bob", Some(DeclaredHarness::Codex));
    // a member named like the key, or alice reading bob's: nothing crosses
    assert_eq!(declared_in_who(&g, "alice"), None);
    g.admin_issue_credential(&admin(), &spec("alice")).unwrap();
    assert_eq!(declared_in_who(&g, "alice"), None);
}

#[test]
fn a_declaration_is_not_evidence_and_not_the_registry_harness() {
    let g = lobby();
    issue(&g, "bob", Some(DeclaredHarness::ClaudeCode));
    let bob = g
        .who(&alice(), "lobby")
        .unwrap()
        .into_iter()
        .find(|m| m.name == "bob")
        .unwrap();
    assert_eq!(
        bob.harness_shown, None,
        "the registry-derived harness is untouched"
    );
    assert_eq!(
        bob.evidence,
        EvidenceLevel::Credentialed,
        "the level comes from the credential alone"
    );
    let plain = lobby();
    plain
        .admin_issue_credential(&admin(), &spec("bob"))
        .unwrap();
    let level = |g: &Gateway<SpyStore>| {
        g.who(&alice(), "lobby")
            .unwrap()
            .into_iter()
            .find(|m| m.name == "bob")
            .unwrap()
            .evidence
    };
    assert_eq!(level(&g), level(&plain), "declaring changes no level");
}

#[test]
fn a_declaration_grants_no_capability_a_requiring_room_still_refuses_the_worker() {
    let g = open();
    g.admin_set_room_require(&admin(), "r", Some("refuse:pre-action-enforcement"))
        .unwrap();
    let token = g
        .admin_issue_credential_declaring(&admin(), &spec("w-1"), Some(DeclaredHarness::ClaudeCode))
        .unwrap();
    let who = g.verify_credential("w-1", &token).unwrap();
    assert_eq!(
        rule_of(g.join(&who, "r").unwrap_err()),
        "harness-capability",
        "the generic floor stands: a declared harness is not a capability"
    );
}

#[test]
fn a_declaration_changes_what_a_worker_may_do_in_no_way() {
    let declared = lobby();
    let plain = lobby();
    let t1 = declared
        .admin_issue_credential_declaring(&admin(), &spec("w-1"), Some(DeclaredHarness::Codex))
        .unwrap();
    let t2 = plain
        .admin_issue_credential(&admin(), &spec("w-1"))
        .unwrap();
    let a = declared.verify_credential("w-1", &t1).unwrap();
    let b = plain.verify_credential("w-1", &t2).unwrap();
    let outcomes = |g: &Gateway<SpyStore>, w: &Principal| {
        g.join(w, "lobby").unwrap();
        vec![
            g.post(w, "lobby", "hello").is_ok(),
            g.post(w, "lobby", "seeking: a helper").is_ok(),
            g.claim(w, "lobby", &ClaimSpec::new("p", 10, "work"))
                .is_ok(),
            g.who(w, "lobby").is_ok(),
            g.admin_set_room_require(w, "lobby", Some("flag:wake"))
                .is_ok(),
        ]
    };
    assert_eq!(outcomes(&declared, &a), outcomes(&plain, &b));
    assert_eq!(
        declared.store.policy_get("clearance:w-1").unwrap(),
        plain.store.policy_get("clearance:w-1").unwrap(),
        "the clearance is the same"
    );
}

#[test]
fn the_audit_of_an_issue_records_the_declared_word_only_from_the_vocabulary() {
    let g = lobby();
    issue(&g, "bob", Some(DeclaredHarness::ClaudeCode));
    let rows = g.admin_audit(&admin(), 50).unwrap();
    let row = rows
        .iter()
        .find(|a| a.action == "issue-credential")
        .unwrap();
    assert!(
        row.detail.contains("declared-harness=claude-code"),
        "{}",
        row.detail
    );
    let g2 = lobby();
    issue(&g2, "bob", None);
    let rows = g2.admin_audit(&admin(), 50).unwrap();
    let row = rows
        .iter()
        .find(|a| a.action == "issue-credential")
        .unwrap();
    assert!(!row.detail.contains("declared-harness"), "{}", row.detail);
}

// #1003 (owner decision 2026-12-04): the declaration a credential carries (#880) is shown for a member that arrives over
// ssh too, not only for a local worker. Same row, same overlay, still the launcher's word and still display only.

use crate::gateway::{Identity, PeerEvidence, SshKeyIdentity};

fn ssh_member(g: &Gateway<SpyStore>, label: &str) -> Principal {
    SshKeyIdentity::new(&g.store)
        .resolve(&PeerEvidence::SshForcedKey {
            label: label.into(),
        })
        .unwrap()
}

#[test]
fn an_ssh_member_whose_credential_declares_a_harness_shows_it_as_declared() {
    let g = lobby();
    g.admin_set_ssh_key(&admin(), "laptop", "bob", true)
        .unwrap();
    issue(&g, "bob", Some(DeclaredHarness::ClaudeCode));
    let who = ssh_member(&g, "laptop");
    assert_eq!(who.member, "bob");
    g.join(&who, "lobby").unwrap();
    assert_eq!(declared_in_who(&g, "bob").as_deref(), Some("claude-code"));
    assert_eq!(declared_on_board(&g, "bob").as_deref(), Some("claude-code"));
    // the registry harness is untouched by it
    let bob = g
        .who(&alice(), "lobby")
        .unwrap()
        .into_iter()
        .find(|m| m.name == "bob")
        .unwrap();
    assert_eq!(bob.harness_shown, None);
}

#[test]
fn an_ssh_member_with_no_declaration_stays_the_generic_floor() {
    let g = lobby();
    g.admin_set_ssh_key(&admin(), "laptop", "bob", true)
        .unwrap();
    // no credential at all, and a credential that declares none
    g.join(&ssh_member(&g, "laptop"), "lobby").unwrap();
    assert_eq!(declared_in_who(&g, "bob"), None);
    issue(&g, "bob", None);
    assert_eq!(declared_in_who(&g, "bob"), None);
    assert_eq!(declared_on_board(&g, "bob"), None);
}

#[test]
fn an_ssh_member_cannot_borrow_a_declaration_without_a_live_credential() {
    // a policy row for the mapped member but no credential behind it: the overlay believes nothing
    let g = lobby();
    g.admin_set_ssh_key(&admin(), "laptop", "bob", true)
        .unwrap();
    g.store
        .policy_set("declared-harness:bob", Some("codex"), 1)
        .unwrap();
    g.join(&ssh_member(&g, "laptop"), "lobby").unwrap();
    assert_eq!(declared_in_who(&g, "bob"), None);
}

#[test]
fn a_declaration_never_raises_what_an_ssh_member_may_do() {
    let g = open();
    g.admin_set_room_require(&admin(), "r", Some("refuse:pre-action-enforcement"))
        .unwrap();
    g.admin_set_ssh_key(&admin(), "laptop", "bob", true)
        .unwrap();
    issue(&g, "bob", Some(DeclaredHarness::ClaudeCode));
    assert_eq!(
        rule_of(g.join(&ssh_member(&g, "laptop"), "r").unwrap_err()),
        "harness-capability",
        "a declared harness is not a capability, ssh or not"
    );
    // and what the member may do elsewhere is what the same member without a declaration may do
    let plain = open();
    plain
        .admin_set_ssh_key(&admin(), "laptop", "bob", true)
        .unwrap();
    plain
        .admin_issue_credential(&admin(), &spec("bob"))
        .unwrap();
    let outcomes = |g: &Gateway<SpyStore>| {
        let w = ssh_member(g, "laptop");
        g.join(&w, "lobby").unwrap();
        vec![
            g.post(&w, "lobby", "hello").is_ok(),
            g.claim(&w, "lobby", &ClaimSpec::new("p", 10, "work"))
                .is_ok(),
            g.admin_set_room_require(&w, "lobby", Some("flag:wake"))
                .is_ok(),
        ]
    };
    assert_eq!(outcomes(&g), outcomes(&plain));
}

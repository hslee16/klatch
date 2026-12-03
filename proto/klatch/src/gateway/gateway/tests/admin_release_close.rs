//! #1725 item 2: two narrow admin acts. `admin_release_claim` lets go of exactly one live claim, whoever holds it;
//! `admin_close_ask` ends exactly one ask as a human close. Both are the human's alone, audited, and echo no text.

use super::*;

fn ada() -> Principal {
    Principal::unattributed("ada")
}

fn paths(g: &Gateway<SpyStore>) -> Vec<String> {
    g.claims(&alice(), "r")
        .unwrap()
        .into_iter()
        .map(|c| c.path)
        .collect()
}

fn open_seqs(g: &Gateway<SpyStore>) -> Vec<i64> {
    g.open_asks(&alice(), "r")
        .unwrap()
        .into_iter()
        .map(|a| a.seq)
        .collect()
}

fn audit_of(g: &Gateway<SpyStore>, action: &str) -> Vec<(String, String)> {
    g.store
        .audit_log(50)
        .unwrap()
        .into_iter()
        .filter(|r| r.action == action)
        .map(|r| (r.target, r.detail))
        .collect()
}

#[test]
fn releasing_one_claim_leaves_the_other_claims_of_its_holder() {
    let (g, _) = timed();
    g.join(&alice(), "r").unwrap();
    g.claim(&bob(), "r", &ClaimSpec::new("a.rs", 600, "SECRET-REASON"))
        .unwrap();
    g.claim(&bob(), "r", &ClaimSpec::new("b.rs", 600, ""))
        .unwrap();
    g.admin_release_claim(&admin(), "r", "a.rs").unwrap();
    assert_eq!(paths(&g), ["b.rs"]);
    // the path is free for anyone now
    g.claim(&alice(), "r", &ClaimSpec::new("a.rs", 600, ""))
        .unwrap();
}

#[test]
fn a_path_with_no_live_claim_is_refused_and_nothing_is_audited() {
    let (g, t) = timed();
    g.join(&alice(), "r").unwrap();
    g.claim(&bob(), "r", &ClaimSpec::new("a.rs", 60, ""))
        .unwrap();
    let e = g
        .admin_release_claim(&admin(), "r", "other.rs")
        .unwrap_err();
    assert!(matches!(e, Error::NotFound(_)), "{e:?}");
    // a lapsed claim is no live claim
    t.set(t.get() + 3_600);
    let e = g.admin_release_claim(&admin(), "r", "a.rs").unwrap_err();
    assert!(matches!(e, Error::NotFound(_)), "{e:?}");
    assert!(audit_of(&g, "release-claim").is_empty());
}

#[test]
fn the_room_and_the_path_are_checked() {
    let (g, _) = timed();
    assert!(is_invalid(g.admin_release_claim(&admin(), "bad room", "a")));
    assert!(is_invalid(g.admin_release_claim(&admin(), "r", "")));
    assert!(is_invalid(g.admin_release_claim(
        &admin(),
        "r",
        "a\u{1b}[2J"
    )));
    assert!(is_invalid(g.admin_close_ask(&admin(), "bad room", 1)));
    assert!(is_invalid(g.admin_close_ask(&admin(), "r", 0)));
}

#[test]
fn the_release_is_audited_naming_the_holder_and_no_other_text() {
    let (g, _) = timed();
    g.join(&alice(), "r").unwrap();
    g.claim(&bob(), "r", &ClaimSpec::new("a.rs", 600, "SECRET-REASON"))
        .unwrap();
    g.admin_release_claim(&admin(), "r", "a.rs").unwrap();
    let rows = audit_of(&g, "release-claim");
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].0, "r/a.rs");
    assert!(rows[0].1.contains("bob"), "{rows:?}");
    assert!(!format!("{rows:?}").contains("SECRET"), "{rows:?}");
}

#[test]
fn closing_one_ask_leaves_the_others_open() {
    let (g, _) = timed();
    g.post(&alice(), "r", "seeking: one").unwrap();
    g.post(&bob(), "r", "seeking: two").unwrap();
    g.post(&alice(), "r", "seeking: three").unwrap();
    assert_eq!(open_seqs(&g), [1, 2, 3]);
    g.admin_close_ask(&admin(), "r", 2).unwrap();
    assert_eq!(open_seqs(&g), [1, 3]);
}

#[test]
fn the_close_is_the_standard_word_so_the_close_outcome_reads_unresolved() {
    let (g, _) = timed();
    g.post(&alice(), "r", "seeking: one").unwrap();
    g.admin_close_ask(&admin(), "r", 1).unwrap();
    let words = g.store.words("r", &["closed #"]).unwrap();
    assert_eq!(words.len(), 1, "{words:?}");
    assert_eq!(words[0].body, "closed #1 unresolved");
    assert_eq!(words[0].sender, "admin");
}

#[test]
fn the_close_leaves_no_member_row_for_the_human_in_the_room() {
    let (g, _) = timed();
    g.post(&alice(), "r", "seeking: one").unwrap();
    g.admin_close_ask(&admin(), "r", 1).unwrap();
    let names: Vec<String> = g
        .who(&alice(), "r")
        .unwrap()
        .into_iter()
        .map(|m| m.name)
        .collect();
    assert_eq!(names, ["alice"]);
}

#[test]
fn a_review_ask_is_closed_too() {
    let (g, _) = timed();
    g.post(&alice(), "r", "seeking: review: PR #7").unwrap();
    g.post(&alice(), "r", "seeking: plain").unwrap();
    g.admin_close_ask(&admin(), "r", 1).unwrap();
    g.admin_close_ask(&admin(), "r", 2).unwrap();
    assert!(open_seqs(&g).is_empty());
}

#[test]
fn an_ask_that_is_not_open_is_refused() {
    let (g, _) = timed();
    g.post(&alice(), "r", "seeking: one").unwrap();
    g.admin_close_ask(&admin(), "r", 1).unwrap();
    // already closed, a message that is no ask, and a number nobody has
    g.post(&alice(), "r", "hello").unwrap();
    for n in [1, 3, 99] {
        let e = g.admin_close_ask(&admin(), "r", n).unwrap_err();
        assert!(matches!(e, Error::NotFound(_)), "{n}: {e:?}");
    }
    assert_eq!(audit_of(&g, "close-ask").len(), 1);
}

#[test]
fn the_close_is_audited_with_the_asker_and_no_text() {
    let (g, _) = timed();
    g.post(&alice(), "r", "seeking: SECRET-ASK-TEXT").unwrap();
    g.admin_close_ask(&admin(), "r", 1).unwrap();
    let rows = audit_of(&g, "close-ask");
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].0, "r/1");
    assert!(rows[0].1.contains("alice"), "{rows:?}");
    assert!(!format!("{rows:?}").contains("SECRET"), "{rows:?}");
}

#[test]
fn an_admin_agent_and_a_plain_member_are_refused_both_acts() {
    let (g, _) = timed();
    g.join(&alice(), "r").unwrap();
    g.post(&alice(), "r", "seeking: one").unwrap();
    g.claim(&bob(), "r", &ClaimSpec::new("a.rs", 600, ""))
        .unwrap();
    g.admin_set_admin_agent(&admin(), "ada", true).unwrap();
    let g = g.for_members();
    for who in [ada(), bob(), alice()] {
        assert_eq!(
            rule_of(g.admin_release_claim(&who, "r", "a.rs").unwrap_err()),
            "admin-scope",
            "{who:?}"
        );
        assert_eq!(
            rule_of(g.admin_close_ask(&who, "r", 1).unwrap_err()),
            "admin-scope",
            "{who:?}"
        );
    }
    assert_eq!(paths(&g), ["a.rs"]);
    assert_eq!(open_seqs(&g), [1]);
    assert!(audit_of(&g, "release-claim").is_empty());
    assert!(audit_of(&g, "close-ask").is_empty());
}

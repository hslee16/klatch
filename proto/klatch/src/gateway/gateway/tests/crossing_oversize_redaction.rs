//! A redaction larger than a post may hold is not a verdict (#2522): a post refuses such a body, so a release must
//! never write one. The reviewer's verdict is refused and the item stays waiting, and one already recorded is blocked
//! at release instead of posted.

use super::*;
use crate::domain::Verdict;
use crate::domain::budget::{MAX_DENY_REASON_BYTES, MAX_POST_BYTES};
use crate::store::{ReviewResolution, SqliteStore};

fn rev() -> Principal {
    Principal::unattributed("rev")
}

/// alice asks for two private messages to cross into `open`; rev reviews. Returns the two queue ids.
fn two_waiting() -> (Gateway<SpyStore>, i64, i64) {
    let g = Gateway::new(
        SpyStore::over(SqliteStore::open_in_memory().unwrap()),
        FixedClock(1_000),
        AllowAll,
    );
    g.store
        .policy_set("label:vault", Some("private"), 100)
        .unwrap();
    g.admin_set_clearance(&admin(), "alice", "private").unwrap();
    g.admin_set_clearance(&admin(), "rev", "private").unwrap();
    g.join(&alice(), "vault").unwrap();
    g.post(&alice(), "vault", "the plan is blue").unwrap();
    g.post(&alice(), "vault", "the second plan").unwrap();
    g.join(&alice(), "open").unwrap();
    g.admin_set_reviewer(&admin(), "rev", true).unwrap();
    let first = g.request_crossing(&alice(), "vault", 1, "open").unwrap();
    let second = g.request_crossing(&alice(), "vault", 2, "open").unwrap();
    (g, first, second)
}

fn in_open(g: &Gateway<SpyStore>) -> Vec<String> {
    let posted = g.store.tail("open", 0, 10).unwrap();
    posted.into_iter().map(|m| m.body).collect()
}

/// Longer than a post may hold: by one byte, and counted in bytes, not characters.
fn oversize() -> [String; 2] {
    [
        "x".repeat(MAX_POST_BYTES + 1),
        "\u{e9}".repeat(MAX_POST_BYTES / 2 + 1),
    ]
}

#[test]
fn an_oversize_redaction_is_refused_and_the_item_stays_waiting() {
    let (g, first, _) = two_waiting();
    let audits = g.admin_audit(&admin(), 50).unwrap().len();
    for long in oversize() {
        let e = g
            .review_verdict(&rev(), first, &Verdict::Redact(long))
            .expect_err("an oversize redaction was taken");
        assert!(
            matches!(&e, Error::Invalid(why) if why.contains("too large") && why.contains("32768")),
            "{e}"
        );
    }
    assert!(in_open(&g).is_empty());
    let next = g.review_next(&rev()).unwrap().expect("it still waits");
    assert_eq!(next.id, first);
    assert_eq!(g.admin_audit(&admin(), 50).unwrap().len(), audits);
    assert_eq!(g.my_crossings(&alice(), 5).unwrap()[1].state, "waiting");
    // and it still takes a redaction of exactly the most a post may hold
    let most = "y".repeat(MAX_POST_BYTES);
    g.review_verdict(&rev(), first, &Verdict::Redact(most.clone()))
        .unwrap();
    assert_eq!(in_open(&g), [most]);
}

#[test]
fn an_oversize_redaction_already_recorded_is_blocked_at_release_and_the_next_item_goes_on() {
    let (g, first, second) = two_waiting();
    // as an earlier build could record it and stop before applying it
    let long = "x".repeat(MAX_POST_BYTES + 1);
    for recorded in [
        ReviewResolution::new(first, "redact", "").redacting(&long),
        ReviewResolution::new(second, "allow", ""),
    ] {
        assert!(g.store.resolve_review(&recorded, 1_000).unwrap());
    }
    let applied = g.release_crossings(&admin()).unwrap();
    assert_eq!(applied, [(first, "blocked"), (second, "released")]);
    assert_eq!(in_open(&g), ["the second plan"]);
    let mine = g.my_crossings(&alice(), 5).unwrap();
    let told = mine.iter().find(|c| c.id == first).unwrap();
    assert_eq!(told.state, "blocked");
    assert!(told.why.contains("(too-large)"), "{}", told.why);
}

#[test]
fn an_oversize_deny_reason_is_refused_and_the_item_stays_waiting() {
    // #2578, #2674: a reason is held whole in the queue row and the audit, so it has a limit of its own, far below a post
    assert_eq!(MAX_DENY_REASON_BYTES, 1024);
    let (g, first, _) = two_waiting();
    let audits = g.admin_audit(&admin(), 50).unwrap().len();
    let over = [
        "x".repeat(MAX_DENY_REASON_BYTES + 1),
        "\u{e9}".repeat(MAX_DENY_REASON_BYTES / 2 + 1),
    ];
    for long in over {
        let e = g
            .review_verdict(&rev(), first, &Verdict::Deny(long.clone()))
            .expect_err("an oversize deny reason was taken");
        assert!(
            matches!(&e, Error::Invalid(why) if why.contains("too large") && why.contains("1024") && !why.contains(&long[..64])),
            "{e}"
        );
    }
    let next = g.review_next(&rev()).unwrap().expect("it still waits");
    assert_eq!(next.id, first);
    assert_eq!(g.admin_audit(&admin(), 50).unwrap().len(), audits);
    assert_eq!(g.my_crossings(&alice(), 5).unwrap()[0].state, "waiting");
    // exactly the limit is taken
    g.review_verdict(
        &rev(),
        first,
        &Verdict::Deny("y".repeat(MAX_DENY_REASON_BYTES)),
    )
    .unwrap();
    assert!(g.review_next(&rev()).unwrap().is_none_or(|n| n.id != first));
}

#[test]
fn a_redaction_over_the_reason_limit_is_still_taken_up_to_a_post() {
    let (g, first, _) = two_waiting();
    let text = "z".repeat(MAX_DENY_REASON_BYTES + 1);
    g.review_verdict(&rev(), first, &Verdict::Redact(text.clone()))
        .unwrap();
    assert_eq!(in_open(&g), [text]);
}

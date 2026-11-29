//! #1748: the refusal row kept for a requester at the crossing cap is throttled to one a minute per member. The
//! throttle's look and its write are one step in the store, so two processes of one member cannot each write a row in
//! the same minute. Every test races a second connection to the same database file into the window between the two.

use super::*;
use crate::store::insecure_test_key;
use crate::store::{NewRefusal, SqliteStore};
use std::time::Duration;

fn cap_rows(g: &Gateway<SpyStore>) -> usize {
    g.my_refusals(&alice(), 1000)
        .unwrap()
        .iter()
        .filter(|r| r.rule == "crossing-cap")
        .count()
}

/// A gateway over a file store with alice at a cap of one: one crossing waiting, a second message to ask for, and a
/// second connection to the same file (the other process of alice) that the test races in.
fn at_the_cap(name: &str) -> (Gateway<SpyStore>, Rc<SqliteStore>) {
    let path = crate::store::test_dir::temp_db(name);
    let key = insecure_test_key();
    let open = || SqliteStore::open_with_timeout(&path, &key, Duration::from_millis(5000)).unwrap();
    let g = Gateway::new(SpyStore::over(open()), FixedClock(1_000), AllowAll);
    g.store
        .policy_set("label:vault", Some("private"), 100)
        .unwrap();
    g.admin_set_clearance(&admin(), "alice", "private").unwrap();
    g.join(&alice(), "vault").unwrap();
    g.post(&alice(), "vault", "the plan is blue").unwrap();
    g.post(&alice(), "vault", "the plan is green").unwrap();
    g.join(&alice(), "open").unwrap();
    g.admin_set_crossing_cap(&admin(), Some(1)).unwrap();
    g.request_crossing(&alice(), "vault", 1, "open").unwrap();
    (g, Rc::new(open()))
}

#[test]
fn two_processes_refused_in_the_same_minute_keep_one_refusal_row() {
    let (g, other) = at_the_cap("throttle-race");
    let rival = other.clone();
    let landed = std::cell::Cell::new(false);
    *g.store.in_refusal_window.borrow_mut() = Some(Box::new(move || {
        // once: the breaker reads the record too, and that read is not the window
        if landed.replace(true) {
            return;
        }
        // the other process of alice is refused too, and writes its row in the window between this one's look and write
        let _ = rival.record_refusal(
            &NewRefusal::new("alice", "vault", "crossing", "crossing-cap"),
            1_000,
        );
    }));
    let e = g
        .request_crossing(&alice(), "vault", 2, "open")
        .unwrap_err();
    assert_eq!(rule_of(e), "crossing-cap", "the request is still refused");
    assert_eq!(cap_rows(&g), 1, "one row a minute, not one per process");
}

/// Put alice at the breaker's count of safety refusals, written straight to the store so no gateway call has run the
/// breaker: it is waiting for its next look.
fn seed_safety_refusals(g: &Gateway<SpyStore>) {
    use super::super::tripwire::BREAKER_REFUSALS;
    for _ in 0..BREAKER_REFUSALS {
        g.store
            .record_refusal(&NewRefusal::new("alice", "vault", "post", "label"), 1_000)
            .unwrap();
    }
}

fn tripped(g: &Gateway<SpyStore>) -> bool {
    g.store.policy_get("trip:member:alice").unwrap().is_some()
}

#[test]
fn a_refusal_that_is_kept_gives_the_breaker_its_look() {
    // intended: the breaker looks after a refusal that was written, as after any other
    let (g, _other) = at_the_cap("throttle-breaker-written");
    seed_safety_refusals(&g);
    assert!(g.request_crossing(&alice(), "vault", 2, "open").is_err());
    assert_eq!(cap_rows(&g), 1);
    assert!(tripped(&g));
}

#[test]
fn a_refusal_throttled_away_does_not_give_the_breaker_a_look() {
    // intended (as before #1748): a refusal that wrote no row (one is already kept for this minute) runs no breaker, so
    // a flood of capped requests costs the member no more than the one look it already had
    let (g, _other) = at_the_cap("throttle-breaker-throttled");
    assert!(g.request_crossing(&alice(), "vault", 2, "open").is_err());
    assert_eq!(cap_rows(&g), 1);
    seed_safety_refusals(&g);
    assert!(!tripped(&g));
    assert!(g.request_crossing(&alice(), "vault", 2, "open").is_err());
    assert_eq!(cap_rows(&g), 1, "throttled away");
    assert!(!tripped(&g), "no row was written, so no breaker look");
}

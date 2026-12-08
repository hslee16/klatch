//! Klatch moving the time of a lease is not news (#2382): a liveness extension, a park and an unpark leave a member
//! that was up to date with nothing to be told. What was news before the move stays news.

use super::*;
use crate::domain::Parked;

fn take(s: &SqliteStore, room: &str, path: &str, ttl: i64, now: i64) {
    s.claim(&ClaimRequest::new((room, "alice"), path, ttl, ""), now)
        .unwrap();
}

fn park(s: &SqliteStore, back_by: i64, now: i64) {
    let parked = Parked {
        why: "build".into(),
        back_by,
    };
    s.park("alice", &parked, now).unwrap();
}

fn nothing() -> (Pairs, Pairs) {
    (vec![], vec![])
}

fn added(path: &str) -> (Pairs, Pairs) {
    (vec![pair("alice", path)], vec![])
}

#[test]
fn a_lease_extension_is_not_news_in_any_room() {
    let s = store();
    take(&s, "r", "a.rs", 600, 0);
    take(&s, "q", "b.rs", 600, 0);
    assert_eq!(changes(&s, "r", "bob", 1), added("a.rs"));
    assert_eq!(changes(&s, "q", "bob", 1), added("b.rs"));
    assert_eq!(changes(&s, "r", "carol", 1), added("a.rs"));
    assert_eq!(s.retime_member_claims("alice", 700, true).unwrap(), 2);
    assert_eq!(changes(&s, "r", "bob", 101), nothing());
    assert_eq!(changes(&s, "q", "bob", 101), nothing());
    assert_eq!(s.retime_member_claims("alice", 800, true).unwrap(), 2);
    assert_eq!(changes(&s, "r", "carol", 201), nothing());
    assert_eq!(changes(&s, "r", "bob", 201), nothing());
}

#[test]
fn a_claim_put_back_before_anyone_was_told_it_lapsed_is_not_news() {
    let s = store();
    take(&s, "r", "a.rs", 10, 0);
    assert_eq!(changes(&s, "r", "bob", 1), added("a.rs"));
    s.retime_member_claims("alice", 900, true).unwrap();
    assert_eq!(changes(&s, "r", "bob", 500), nothing());
}

#[test]
fn an_extension_does_not_swallow_what_a_member_was_never_shown() {
    let s = store();
    take(&s, "r", "a.rs", 600, 0);
    assert_eq!(changes(&s, "r", "bob", 1), added("a.rs"));
    // alice claims it again, and a second path: neither has been shown when the probe extends them
    take(&s, "r", "a.rs", 900, 2);
    take(&s, "r", "b.rs", 600, 2);
    s.retime_member_claims("alice", 5_000, true).unwrap();
    assert_eq!(
        changes(&s, "r", "bob", 3),
        (vec![pair("alice", "a.rs"), pair("alice", "b.rs")], vec![])
    );
}

#[test]
fn a_release_after_an_extension_is_still_reported() {
    let s = store();
    take(&s, "r", "a.rs", 600, 0);
    assert_eq!(changes(&s, "r", "bob", 1), added("a.rs"));
    s.retime_member_claims("alice", 900, true).unwrap();
    s.release_member_claims("alice", 5).unwrap();
    assert_eq!(
        changes(&s, "r", "bob", 6),
        (vec![], vec![pair("alice", "a.rs")])
    );
}

#[test]
fn a_lease_the_probe_cuts_short_is_still_told_once() {
    // the holder was found gone: the claim ends sooner than the member was told
    let s = store();
    take(&s, "r", "a.rs", 20_000, 0);
    assert_eq!(changes(&s, "r", "bob", 1), added("a.rs"));
    s.retime_member_claims("alice", 310, false).unwrap();
    assert_eq!(changes(&s, "r", "bob", 11), added("a.rs"));
    assert_eq!(changes(&s, "r", "bob", 12), nothing());
}

#[test]
fn parking_re_parking_and_unparking_are_not_news() {
    let s = store();
    take(&s, "r", "a.rs", 600, 0);
    take(&s, "q", "b.rs", 600, 0);
    take(&s, "r", "merge:main", 600, 0);
    let all = vec![pair("alice", "a.rs"), pair("alice", "merge:main")];
    assert_eq!(changes(&s, "r", "bob", 1), (all, vec![]));
    assert_eq!(changes(&s, "q", "bob", 1), added("b.rs"));

    park(&s, 100_000, 10);
    assert_eq!(changes(&s, "r", "bob", 11), nothing(), "stretched");
    assert_eq!(changes(&s, "q", "bob", 11), nothing(), "stretched");

    park(&s, 5_000, 20);
    assert_eq!(changes(&s, "r", "bob", 21), nothing(), "a shorter re-park");

    s.unpark("alice", 30).unwrap();
    assert_eq!(changes(&s, "r", "bob", 31), nothing(), "cut back");
    assert_eq!(changes(&s, "q", "bob", 31), nothing(), "cut back");
}

#[test]
fn a_park_does_not_swallow_what_a_member_was_never_shown() {
    let s = store();
    take(&s, "r", "a.rs", 600, 0);
    assert_eq!(changes(&s, "r", "bob", 1), added("a.rs"));
    take(&s, "r", "a.rs", 900, 2);
    park(&s, 100_000, 3);
    assert_eq!(changes(&s, "r", "bob", 4), added("a.rs"));
}

//! What a claim digest writes (#2973): only what changed for the member. It used to delete and insert again every row
//! the member had been shown, so one new claim in a busy room cost hundreds of writes under the writer lock, and every
//! member's next hook paid it again.

use super::*;

/// The rows written by one `claim_changes`.
fn written(s: &SqliteStore, now: i64) -> (u64, (Pairs, Pairs)) {
    let before = s.conn.total_changes();
    let news = changes(s, "r", "bob", now);
    (s.conn.total_changes() - before, news)
}

fn take(s: &SqliteStore, path: &str, now: i64) {
    s.claim(&ClaimRequest::new(("r", "alice"), path, 600, ""), now)
        .unwrap();
}

#[test]
fn a_new_claim_writes_one_row_however_many_were_already_shown() {
    let s = store();
    for i in 0..50 {
        take(&s, &format!("f{i}"), 0);
    }
    assert_eq!(written(&s, 0).0, 50);
    take(&s, "new", 0);
    let (rows, news) = written(&s, 0);
    assert_eq!(news, (vec![pair("alice", "new")], vec![]));
    assert_eq!(rows, 1);
}

#[test]
fn a_released_claim_removes_one_row_and_a_retaken_one_updates_one() {
    let s = store();
    for i in 0..20 {
        take(&s, &format!("f{i}"), 0);
    }
    written(&s, 0);
    s.release_at("r", "alice", "f3", 1).unwrap();
    let (rows, news) = written(&s, 1);
    assert_eq!(news, (vec![], vec![pair("alice", "f3")]));
    assert_eq!(rows, 1);
    // taken again with another expiry: news, and one row moves
    take(&s, "f4", 100);
    let (rows, news) = written(&s, 100);
    assert_eq!(news, (vec![pair("alice", "f4")], vec![]));
    assert_eq!(rows, 1);
    assert_eq!(changes(&s, "r", "bob", 100), (vec![], vec![]));
}

/// A heartbeat, a park or an extension moves a lease and is not news (#2382). It writes the claim, and nothing for
/// the members who were shown it, however many they are.
#[test]
fn moving_a_lease_writes_nothing_for_the_members_who_were_shown_it() {
    let s = store();
    take(&s, "a", 0);
    for who in ["bob", "carol", "dave", "erin"] {
        changes(&s, "r", who, 0);
    }
    // alice is already seen at this second, so a second touch writes nothing
    s.touch("r", "alice", 0).unwrap();
    let before = s.conn.total_changes();
    s.touch("r", "alice", 0).unwrap();
    let idle = s.conn.total_changes() - before;
    assert_eq!(idle, 0);
    s.touch("r", "alice", 10).unwrap();
    let moved = s.conn.total_changes() - before;
    assert_eq!(moved, 2, "the member row and the claim row");
    assert_eq!(changes(&s, "r", "bob", 11), (vec![], vec![]));
    let before = s.conn.total_changes();
    s.retime_member_claims("alice", 9_000, true).unwrap();
    assert_eq!(s.conn.total_changes() - before, 1);
    assert_eq!(changes(&s, "r", "carol", 12), (vec![], vec![]));
}

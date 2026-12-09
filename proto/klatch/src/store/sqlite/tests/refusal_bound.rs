//! The record of refusals is bounded (#2255): a flood of refusals, such as an unauthenticated loopback client sending
//! made-up member names, keeps a bounded number of rows per window and clips the stored text; the rest is counted in
//! the audit summary of the minute, never stored.

use super::*;
use crate::store::NewRefusal;
use crate::store::PolicyStore;
use crate::store::sqlite::api::policy::{MAX_REFUSAL_CHARS, MAX_REFUSAL_ROWS, REFUSAL_WINDOW_SECS};
use crate::store::{SAFETY_RESERVE_ROWS, SAFETY_RESERVE_WINDOW_SECS};

fn summaries(s: &SqliteStore) -> Vec<String> {
    s.audit_log(1000)
        .unwrap()
        .into_iter()
        .filter(|a| a.action == "policy-refusals-throttled")
        .map(|a| a.detail)
        .collect()
}

#[test]
fn a_flood_in_one_window_keeps_a_bounded_number_of_rows_and_counts_the_rest() {
    let s = SqliteStore::open_in_memory().unwrap();
    let extra = 200;
    for i in 0..(MAX_REFUSAL_ROWS + extra) {
        let who = format!("made-up-{i}");
        s.record_refusal(
            &NewRefusal::new(&who, "", "credential", "credential"),
            1_000,
        )
        .unwrap();
    }
    assert_eq!(s.refusals(100_000).unwrap().len(), MAX_REFUSAL_ROWS);
    assert_eq!(summaries(&s), [format!("{extra} refusals throttled")]);
}

#[test]
fn the_newest_rows_are_the_ones_kept_up_to_the_bound_and_the_window_moves_on() {
    let s = SqliteStore::open_in_memory().unwrap();
    for i in 0..MAX_REFUSAL_ROWS {
        let who = format!("m{i}");
        s.record_refusal(&NewRefusal::new(&who, "r", "post", "label"), 1_000)
            .unwrap();
    }
    // inside the window the next one is counted, not stored
    s.record_refusal(&NewRefusal::new("late", "r", "post", "admin-close"), 1_000)
        .unwrap();
    assert_eq!(s.refusals(100_000).unwrap().len(), MAX_REFUSAL_ROWS);
    // once the window has passed the rows are stored again
    s.record_refusal(
        &NewRefusal::new("later", "r", "post", "label"),
        1_000 + REFUSAL_WINDOW_SECS + 1,
    )
    .unwrap();
    let rows = s.refusals(100_000).unwrap();
    assert_eq!(rows.len(), MAX_REFUSAL_ROWS + 1);
    assert_eq!(rows[0].member, "later");
}

#[test]
fn a_few_refusals_are_all_kept_as_before() {
    let s = SqliteStore::open_in_memory().unwrap();
    for i in 0..5 {
        s.record_refusal(&NewRefusal::new("alice", "r", "post", "label"), 10 + i)
            .unwrap();
    }
    assert_eq!(s.refusals(100).unwrap().len(), 5);
    assert!(summaries(&s).is_empty());
}

#[test]
fn stored_text_is_clipped_to_a_bound_whatever_the_caller_gave() {
    let s = SqliteStore::open_in_memory().unwrap();
    let long: String = "\u{202e}x".repeat(5_000);
    s.record_refusal(&NewRefusal::new(&long, &long, &long, &long), 5)
        .unwrap();
    let r = &s.refusals(10).unwrap()[0];
    for field in [&r.member, &r.room, &r.operation, &r.rule] {
        assert!(
            field.chars().count() <= MAX_REFUSAL_CHARS,
            "{} characters kept",
            field.chars().count()
        );
        assert!(!field.is_empty());
    }
}

#[test]
fn text_within_the_bound_is_stored_as_it_is() {
    let s = SqliteStore::open_in_memory().unwrap();
    let exact = "a".repeat(MAX_REFUSAL_CHARS);
    s.record_refusal(&NewRefusal::new(&exact, "r\u{e9}", "post", "label"), 5)
        .unwrap();
    let r = &s.refusals(10).unwrap()[0];
    assert_eq!(
        (r.member.as_str(), r.room.as_str()),
        (exact.as_str(), "r\u{e9}")
    );
}

/// Fill the window with refusals of a rule the breaker ignores (#2343).
fn fill_the_window(s: &SqliteStore, now: i64) {
    for i in 0..MAX_REFUSAL_ROWS {
        let who = format!("flood-{i}");
        s.record_refusal(&NewRefusal::new(&who, "", "credential", "credential"), now)
            .unwrap();
    }
}

fn rows_of(s: &SqliteStore, who: &str) -> usize {
    s.refusals_of(who, 100_000).unwrap().len()
}

#[test]
fn a_safety_refusal_is_kept_in_a_full_window_up_to_the_reserve_of_its_member() {
    let s = SqliteStore::open_in_memory().unwrap();
    fill_the_window(&s, 1_000);
    for _ in 0..(SAFETY_RESERVE_ROWS + 3) {
        s.record_refusal(&NewRefusal::new("bob", "vault", "post", "clearance"), 1_001)
            .unwrap();
    }
    assert_eq!(rows_of(&s, "bob"), SAFETY_RESERVE_ROWS);
    assert_eq!(
        s.refusals(100_000).unwrap().len(),
        MAX_REFUSAL_ROWS + SAFETY_RESERVE_ROWS
    );
    // the rest is still counted as throttled
    assert_eq!(summaries(&s), ["3 refusals throttled".to_string()]);
}

#[test]
fn a_rule_that_is_not_a_safety_rule_gets_no_reserve_in_a_full_window() {
    let s = SqliteStore::open_in_memory().unwrap();
    fill_the_window(&s, 1_000);
    for rule in ["admin-close", "credential", "rate-limit"] {
        s.record_refusal(&NewRefusal::new("bob", "r", "post", rule), 1_001)
            .unwrap();
    }
    assert_eq!(rows_of(&s, "bob"), 0);
}

#[test]
fn the_reserve_is_per_member_and_other_rows_of_the_member_do_not_use_it() {
    let s = SqliteStore::open_in_memory().unwrap();
    // before the flood, bob has non-safety rows only
    for _ in 0..10 {
        s.record_refusal(&NewRefusal::new("bob", "r", "post", "admin-close"), 990)
            .unwrap();
    }
    fill_the_window(&s, 1_000);
    for member in ["bob", "carol"] {
        for _ in 0..(SAFETY_RESERVE_ROWS + 2) {
            s.record_refusal(&NewRefusal::new(member, "v", "post", "label"), 1_001)
                .unwrap();
        }
    }
    assert_eq!(rows_of(&s, "carol"), SAFETY_RESERVE_ROWS);
    assert_eq!(rows_of(&s, "bob"), 10 + SAFETY_RESERVE_ROWS);
}

#[test]
fn the_reserve_counts_safety_rows_of_the_last_breaker_window_only() {
    let s = SqliteStore::open_in_memory().unwrap();
    for _ in 0..SAFETY_RESERVE_ROWS {
        s.record_refusal(&NewRefusal::new("bob", "v", "post", "label"), 100)
            .unwrap();
    }
    let later = 100 + SAFETY_RESERVE_WINDOW_SECS + 1;
    fill_the_window(&s, later);
    s.record_refusal(&NewRefusal::new("bob", "v", "post", "label"), later + 1)
        .unwrap();
    assert_eq!(rows_of(&s, "bob"), SAFETY_RESERVE_ROWS + 1);
}

/// The plan SQLite chooses for `sql` with `bob` and a time bound, as one string.
fn refusal_plan(s: &SqliteStore, sql: &str) -> String {
    let mut stmt = s
        .conn
        .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
        .unwrap();
    stmt.query_map(rusqlite::params!["bob", 0], |r| r.get::<_, String>(3))
        .unwrap()
        .map(|d| d.unwrap())
        .collect::<Vec<_>>()
        .join("; ")
}

#[test]
fn the_per_member_refusal_lookups_search_the_member_index_not_the_table() {
    let s = store();
    for sql in [
        "SELECT rule FROM refusals WHERE member=?1 AND ts>=?2 ORDER BY id",
        "SELECT 1 FROM refusals WHERE member=?1 AND rule='scrub' AND ts>=?2",
    ] {
        let plan = refusal_plan(&s, sql);
        assert!(
            plan.contains("refusals_member_ts"),
            "must search refusals_member_ts, got: {plan}"
        );
        assert!(!plan.contains("SCAN refusals"), "scans the table: {plan}");
    }
}

#[test]
fn the_throttled_record_clips_its_text_too_and_still_throttles_the_clipped_member() {
    let s = SqliteStore::open_in_memory().unwrap();
    let long: String = "x".repeat(5_000);
    let entry = NewRefusal::new(&long, &long, &long, &long);
    assert!(s.record_refusal_unless_recent(&entry, 5, 60).unwrap());
    let r = &s.refusals(10).unwrap()[0];
    for field in [&r.member, &r.room, &r.operation, &r.rule] {
        assert_eq!(field.chars().count(), MAX_REFUSAL_CHARS);
    }
    assert!(
        !s.record_refusal_unless_recent(&entry, 6, 60).unwrap(),
        "the same refusal inside the window is throttled"
    );
}

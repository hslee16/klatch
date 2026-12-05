//! The record of refusals is bounded (#2255): a flood of refusals, such as an unauthenticated loopback client sending
//! made-up member names, keeps a bounded number of rows per window and clips the stored text; the rest is counted in
//! the audit summary of the minute, never stored.

use super::*;
use crate::store::NewRefusal;
use crate::store::PolicyStore;
use crate::store::sqlite::api::policy::{MAX_REFUSAL_CHARS, MAX_REFUSAL_ROWS, REFUSAL_WINDOW_SECS};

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
    s.record_refusal(&NewRefusal::new("late", "r", "post", "label"), 1_000)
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

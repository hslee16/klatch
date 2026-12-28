//! The record of claims on `pr:N` (#3248).

use super::*;
use crate::store::sqlite::pr_claims::PR_CLAIM_CAP;

fn claim(s: &SqliteStore, room: &str, number: i64, title: &str, now: i64) {
    let path = format!("pr:{number}");
    s.claim(&ClaimRequest::new((room, "bob"), &path, 1, title), now)
        .unwrap();
}

fn kept(s: &SqliteStore, room: &str) -> Vec<(String, String, i64)> {
    s.pr_claims(room)
        .unwrap()
        .into_iter()
        .map(|c| (c.path, c.reason, c.since))
        .collect()
}

#[test]
fn a_later_claim_keeps_the_first_time_and_an_empty_reason_keeps_the_title() {
    let s = store();
    claim(&s, "r", 7, "add it", 100);
    claim(&s, "r", 7, "", 200);
    assert_eq!(kept(&s, "r"), [("pr:7".into(), "add it".into(), 100)]);
    claim(&s, "r", 7, "review it", 300);
    assert_eq!(kept(&s, "r"), [("pr:7".into(), "review it".into(), 100)]);
}

#[test]
fn only_the_newest_records_of_a_room_are_kept_and_other_rooms_are_left_alone() {
    let s = store();
    claim(&s, "other", 1, "", 1);
    for n in 0..=PR_CLAIM_CAP {
        claim(&s, "r", n, "", 100 + n * 2);
    }
    let paths: Vec<String> = kept(&s, "r").into_iter().map(|k| k.0).collect();
    assert_eq!(paths.len() as i64, PR_CLAIM_CAP);
    assert_eq!(paths[0], "pr:1", "the oldest went");
    assert_eq!(kept(&s, "other").len(), 1);
}

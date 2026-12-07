//! A release posts under the requester's name, so it asks again whether the requester may post in the target (#2340):
//! the admin's stops, the breaker, the run, clearance, the role and membership. A refusal blocks that one crossing.

use super::*;
use crate::domain::{Judge, ReviewItem, Verdict};

fn rev() -> Principal {
    Principal::unattributed("rev")
}

fn judge() -> Principal {
    Principal::unattributed("judge")
}

struct Yes;

impl Judge for Yes {
    fn judge(&self, _: &ReviewItem) -> Verdict {
        Verdict::Allow
    }
}

/// alice has one crossing of a private message waiting for `open`, which she and bob have joined; rev reviews.
fn waiting() -> (Gateway<SpyStore>, i64) {
    let (g, _) = timed();
    g.store
        .policy_set("label:vault", Some("private"), 100)
        .unwrap();
    g.admin_set_clearance(&admin(), "alice", "private").unwrap();
    g.admin_set_clearance(&admin(), "rev", "private").unwrap();
    g.join(&alice(), "vault").unwrap();
    g.post(&alice(), "vault", "the plan is blue").unwrap();
    g.join(&alice(), "open").unwrap();
    g.join(&bob(), "open").unwrap();
    g.admin_set_reviewer(&admin(), "rev", true).unwrap();
    let id = g.request_crossing(&alice(), "vault", 1, "open").unwrap();
    (g, id)
}

fn posted(g: &Gateway<SpyStore>, room: &str) -> usize {
    g.store.tail(room, 0, 10).unwrap().len()
}

fn alice_is_in_open(g: &Gateway<SpyStore>) -> bool {
    let rooms = g.store.rooms_of("alice").unwrap();
    rooms.iter().any(|r| r == "open")
}

/// Allow the waiting crossing and check that nothing reached `open`, that it is recorded as blocked for good and that
/// the requester is told with the fixed sentence.
fn allow_and_expect_blocked(g: &Gateway<SpyStore>, id: i64) {
    let joined = alice_is_in_open(g);
    g.review_verdict(&rev(), id, &Verdict::Allow).unwrap();
    assert_eq!(posted(g, "open"), 0, "text reached the target");
    assert_eq!(alice_is_in_open(g), joined, "membership changed");
    let row = g.store.reviews(10).unwrap().remove(0);
    assert_eq!(row.applied, "blocked:stopped");
    let log = g.admin_audit(&admin(), 20).unwrap();
    assert!(
        log.iter()
            .any(|l| l.action == "crossing" && l.detail.starts_with("blocked to open by alice")),
        "{log:?}"
    );
    let told = g.my_crossings(&alice(), 10).unwrap().remove(0);
    assert_eq!(told.state, "blocked");
    assert!(told.why.contains("(stopped)"), "{}", told.why);
    assert!(g.release_crossings(&judge()).unwrap().is_empty());
}

#[test]
fn nothing_is_released_into_a_room_the_admin_closed() {
    let (g, id) = waiting();
    g.admin_close_room(&admin(), "open", true).unwrap();
    allow_and_expect_blocked(&g, id);
}

#[test]
fn nothing_is_released_into_a_room_a_tripwire_paused() {
    let (g, id) = waiting();
    g.store
        .set_room_state("open", Some("tripped"), 1_000)
        .unwrap();
    allow_and_expect_blocked(&g, id);
}

#[test]
fn nothing_is_released_while_every_room_is_paused() {
    let (g, id) = waiting();
    g.admin_pause(&admin(), true).unwrap();
    allow_and_expect_blocked(&g, id);
    // it stays blocked after the resume: the requester asks again
    g.admin_pause(&admin(), false).unwrap();
    assert!(g.release_crossings(&judge()).unwrap().is_empty());
    assert_eq!(posted(&g, "open"), 0);
}

#[test]
fn a_removed_requester_gets_neither_a_post_nor_its_membership_back() {
    let (g, id) = waiting();
    g.admin_remove_member(&admin(), "open", "alice").unwrap();
    allow_and_expect_blocked(&g, id);
    assert!(!alice_is_in_open(&g));
}

/// A crossing never makes anyone a member (#679), so lifting the removal does not let it put the member back.
#[test]
fn a_requester_removed_and_allowed_again_but_not_rejoined_is_not_put_back() {
    let (g, id) = waiting();
    g.admin_remove_member(&admin(), "open", "alice").unwrap();
    g.admin_allow_member(&admin(), "open", "alice").unwrap();
    allow_and_expect_blocked(&g, id);
    assert!(!alice_is_in_open(&g));
}

#[test]
fn nothing_is_released_for_a_requester_the_breaker_stopped() {
    let (g, id) = waiting();
    g.store
        .policy_set("trip:member:alice", Some("stopped"), 1_000)
        .unwrap();
    allow_and_expect_blocked(&g, id);
}

#[test]
fn nothing_is_released_when_the_target_is_now_above_the_requesters_clearance() {
    let (g, id) = waiting();
    g.store
        .policy_set("label:open", Some("private"), 1_000)
        .unwrap();
    g.store
        .policy_set("clearance:alice", Some("public"), 1_000)
        .unwrap();
    allow_and_expect_blocked(&g, id);
}

#[test]
fn nothing_is_released_for_a_requester_whose_role_may_no_longer_post() {
    let (g, id) = waiting();
    g.admin_set_reviewer(&admin(), "alice", true).unwrap();
    let joined = alice_is_in_open(&g);
    g.review_verdict(&rev(), id, &Verdict::Allow).unwrap();
    assert_eq!(posted(&g, "open"), 0);
    assert_eq!(alice_is_in_open(&g), joined);
    assert_eq!(g.store.reviews(10).unwrap()[0].applied, "blocked:stopped");
}

/// The judge's path is the same drain: a stopped item is blocked and the one after it still releases.
#[test]
fn the_judge_drain_blocks_the_stopped_item_and_releases_the_next() {
    let (g, first) = waiting();
    g.join(&alice(), "other").unwrap();
    let second = g.request_crossing(&alice(), "vault", 1, "other").unwrap();
    g.admin_close_room(&admin(), "open", true).unwrap();
    crate::gateway::drain(&g.store, &Yes, 2_000).unwrap();
    let out = g.release_crossings(&judge()).unwrap();
    assert!(out.contains(&(first, "blocked")), "{out:?}");
    assert!(out.contains(&(second, "released")), "{out:?}");
    assert_eq!((posted(&g, "open"), posted(&g, "other")), (0, 1));
}

/// The block records nothing against the requester: it made no new attempt, so the breaker does not count it.
#[test]
fn a_stopped_release_adds_no_refusal_record() {
    let (g, id) = waiting();
    g.admin_close_room(&admin(), "open", true).unwrap();
    let before = g.admin_refusals(&admin(), 50).unwrap().len();
    g.review_verdict(&rev(), id, &Verdict::Allow).unwrap();
    assert_eq!(g.admin_refusals(&admin(), 50).unwrap().len(), before);
}

/// With #2337: a canary in the released text pauses the target only when the requester could still post there. The
/// match is refused and recorded either way.
#[test]
fn a_canary_in_the_text_of_a_removed_requester_pauses_nothing() {
    let (g, id) = waiting();
    g.admin_set_room_label(&admin(), "marked", "private")
        .unwrap();
    let body = g.store.tail("marked", 0, 1).unwrap()[0].body.clone();
    let token = body.rsplit(' ').next().unwrap().to_string();
    g.admin_remove_member(&admin(), "open", "alice").unwrap();
    g.review_verdict(&rev(), id, &Verdict::Redact(format!("see {token}")))
        .unwrap();
    assert_eq!(g.store.room_state("open").unwrap(), None);
    assert_eq!(posted(&g, "open"), 0);
    assert_eq!(g.store.reviews(10).unwrap()[0].applied, "blocked:canary");
    let refusals = g.admin_refusals(&admin(), 50).unwrap();
    assert!(refusals.iter().any(|r| r.rule == "canary"), "{refusals:?}");
}

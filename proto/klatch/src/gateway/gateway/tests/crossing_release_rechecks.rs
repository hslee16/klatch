//! What a release asks again about the requester and the room it writes to (#2446, #2526, #2527, #2528). Blocking
//! rechecks end the item (`blocked:stopped`); the limits of a post (the member's rate limit and the room's burst
//! limit) make it wait: it stays due and is released on a later run, without holding up the items after it.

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

/// alice and bob both read the private room `vault` and have joined `open` and `other`; vault#1 is alice's message.
fn world() -> (Gateway<SpyStore>, Rc<std::cell::Cell<i64>>) {
    let (g, t) = timed();
    g.store
        .policy_set("label:vault", Some("private"), 100)
        .unwrap();
    for who in ["alice", "bob", "rev"] {
        g.admin_set_clearance(&admin(), who, "private").unwrap();
    }
    g.admin_set_reviewer(&admin(), "rev", true).unwrap();
    for who in [alice(), bob()] {
        g.join(&who, "vault").unwrap();
        g.join(&who, "open").unwrap();
        g.join(&who, "other").unwrap();
    }
    g.post(&alice(), "vault", "the plan is blue").unwrap();
    // more sources, posted by bob so alice's own post count stays at one
    for i in 2..=6 {
        g.post(&bob(), "vault", &format!("plan note {i}")).unwrap();
    }
    (g, t)
}

fn row(g: &Gateway<SpyStore>, id: i64) -> crate::store::QueuedReview {
    g.store
        .reviews(100)
        .unwrap()
        .into_iter()
        .find(|q| q.id == id)
        .unwrap()
}

fn applied(g: &Gateway<SpyStore>, id: i64) -> String {
    row(g, id).applied
}

fn bodies(g: &Gateway<SpyStore>, room: &str) -> Vec<String> {
    let all = g.store.tail(room, 0, 1000).unwrap();
    all.into_iter().map(|m| m.body).collect()
}

fn allow(g: &Gateway<SpyStore>, id: i64) {
    g.review_verdict(&rev(), id, &Verdict::Allow).unwrap();
}

// ---- #2446: the requester's read of the source

#[test]
fn a_requester_removed_from_the_source_is_not_released() {
    let (g, _) = world();
    let id = g.request_crossing(&alice(), "vault", 1, "open").unwrap();
    g.admin_remove_member(&admin(), "vault", "alice").unwrap();
    allow(&g, id);
    assert_eq!(applied(&g, id), "blocked:stopped");
    assert!(bodies(&g, "open").is_empty());
}

#[test]
fn a_requester_whose_clearance_for_the_source_was_lowered_is_not_released() {
    let (g, _) = world();
    let id = g.request_crossing(&alice(), "vault", 1, "open").unwrap();
    g.admin_set_clearance(&admin(), "alice", "internal")
        .unwrap();
    assert!(
        g.read(&alice(), "vault", false).is_err(),
        "alice can still read"
    );
    allow(&g, id);
    assert_eq!(applied(&g, id), "blocked:stopped");
    assert!(bodies(&g, "open").is_empty());
}

#[test]
fn a_blocked_source_read_stays_blocked_when_the_access_comes_back() {
    let (g, _) = world();
    let id = g.request_crossing(&alice(), "vault", 1, "open").unwrap();
    g.admin_set_clearance(&admin(), "alice", "internal")
        .unwrap();
    allow(&g, id);
    g.admin_set_clearance(&admin(), "alice", "private").unwrap();
    assert!(g.release_crossings(&judge()).unwrap().is_empty());
    assert_eq!(applied(&g, id), "blocked:stopped");
    assert!(bodies(&g, "open").is_empty());
}

#[test]
fn the_told_reason_for_a_lost_source_is_the_stopped_one_and_adds_no_refusal_record() {
    let (g, _) = world();
    let id = g.request_crossing(&alice(), "vault", 1, "open").unwrap();
    g.admin_set_clearance(&admin(), "alice", "internal")
        .unwrap();
    let before = g.admin_refusals(&admin(), 50).unwrap().len();
    allow(&g, id);
    assert_eq!(g.admin_refusals(&admin(), 50).unwrap().len(), before);
    let told = g.my_crossings(&alice(), 10).unwrap().remove(0);
    assert_eq!(told.state, "blocked");
    assert!(told.why.contains("(stopped)"), "{}", told.why);
    assert!(told.why.contains("source"), "{}", told.why);
}

/// A verdict that waits (the requester is at its rate limit) when the run of the source room ends: the run policy is
/// gone, the requester can no longer read the room, and the redaction held in the queue is blocked for good.
#[test]
fn a_waiting_crossing_from_a_run_room_whose_run_ended_is_blocked() {
    let (g, t) = world();
    g.admin_run_create(&admin(), "r1").unwrap();
    g.store
        .policy_set("label:run.r1.notes", Some("private"), 100)
        .unwrap();
    g.join(&alice(), "run.r1.notes").unwrap();
    g.post(&alice(), "run.r1.notes", "run secret").unwrap();
    g.admin_set_member_rate_limit(&admin(), "alice", Some((2, 600)))
        .unwrap();
    let id = g
        .request_crossing(&alice(), "run.r1.notes", 1, "open")
        .unwrap();
    g.review_verdict(&rev(), id, &Verdict::Redact("a summary".into()))
        .unwrap();
    assert_eq!(applied(&g, id), "", "alice is at her limit, so it waits");
    g.store.policy_set("run:r1", None, 1_001).unwrap();
    t.set(1_000 + 601);
    assert_eq!(
        g.release_crossings(&judge()).unwrap(),
        vec![(id, "blocked")]
    );
    assert_eq!(applied(&g, id), "blocked:stopped");
    assert!(bodies(&g, "open").is_empty());
}

/// Ending a run deletes its rooms and their queue rows, so a crossing from them is never released.
#[test]
fn ending_the_run_of_the_source_drops_the_crossing_before_any_release() {
    let (g, _) = world();
    g.admin_run_create(&admin(), "r1").unwrap();
    g.store
        .policy_set("label:run.r1.notes", Some("private"), 100)
        .unwrap();
    g.join(&alice(), "run.r1.notes").unwrap();
    g.post(&alice(), "run.r1.notes", "run secret").unwrap();
    let id = g
        .request_crossing(&alice(), "run.r1.notes", 1, "open")
        .unwrap();
    g.admin_run_end(&admin(), "r1", None).unwrap();
    assert!(
        g.review_verdict(&rev(), id, &Verdict::Redact("a summary".into()))
            .is_err()
    );
    assert!(bodies(&g, "open").is_empty());
}

fn worker(g: &Gateway<SpyStore>) -> Principal {
    let token = g
        .admin_issue_credential(
            &admin(),
            &CredentialSpec {
                member: "w-1",
                clearance: "private",
                ttl: 600,
                max_life: None,
                parent: Some("lead"),
            },
        )
        .unwrap();
    g.verify_credential("w-1", &token).unwrap()
}

/// The owner chose not to block on a revoked credential: a normal session end sets the same flag.
#[test]
fn a_requester_whose_credential_ended_after_the_request_is_still_released() {
    let (g, _) = world();
    let who = worker(&g);
    g.join(&who, "vault").unwrap();
    g.join(&who, "open").unwrap();
    let id = g.request_crossing(&who, "vault", 1, "open").unwrap();
    assert!(g.end_credential(&who).unwrap());
    assert!(g.store.credential("w-1").unwrap().unwrap().revoked);
    allow(&g, id);
    assert_eq!(applied(&g, id), "released");
}

// ---- #2526 and #2527: a release waits for the limits of a post

fn open_posts(g: &Gateway<SpyStore>) -> usize {
    bodies(g, "open").len()
}

/// A crossing from bob (not at any limit) asked after alice's.
fn bobs_crossing(g: &Gateway<SpyStore>, to: &str) -> i64 {
    g.request_crossing(&bob(), "vault", 2, to).unwrap()
}

#[test]
fn a_release_waits_while_the_requester_is_at_its_rate_limit() {
    let (g, t) = world();
    // alice has posted once in vault; her limit is two posts in ten minutes
    g.admin_set_member_rate_limit(&admin(), "alice", Some((2, 600)))
        .unwrap();
    let first = g.request_crossing(&alice(), "vault", 1, "open").unwrap();
    let second = g.request_crossing(&alice(), "vault", 1, "other").unwrap();
    allow(&g, first);
    allow(&g, second);
    // the first release used her second post; the next one waits and stays due
    assert_eq!(applied(&g, first), "released");
    assert_eq!(applied(&g, second), "");
    assert_eq!(bodies(&g, "other").len(), 0);
    assert_eq!(g.store.unapplied_reviews(10).unwrap().len(), 1);
    // running again changes nothing and ends
    assert!(g.release_crossings(&judge()).unwrap().is_empty());
    assert_eq!(applied(&g, second), "");
    // the requester sees it as approved and waiting, not blocked
    let told = g.my_crossings(&alice(), 10).unwrap();
    let told = told.iter().find(|c| c.id == second).unwrap();
    assert_eq!(told.state, "approved");
    // once the window has passed it is released, once
    t.set(1_000 + 601);
    assert_eq!(
        g.release_crossings(&judge()).unwrap(),
        vec![(second, "released")]
    );
    assert_eq!(bodies(&g, "other").len(), 1);
    assert!(g.release_crossings(&judge()).unwrap().is_empty());
    assert_eq!(bodies(&g, "other").len(), 1);
}

#[test]
fn a_waiting_release_does_not_hold_up_the_items_after_it() {
    let (g, t) = world();
    g.admin_set_member_rate_limit(&admin(), "alice", Some((1, 600)))
        .unwrap();
    // alice is already at her limit (her post in vault); bob asked later and is not
    let alices = g.request_crossing(&alice(), "vault", 1, "open").unwrap();
    let bobs = bobs_crossing(&g, "open");
    allow(&g, alices);
    assert_eq!(applied(&g, alices), "");
    allow(&g, bobs);
    assert_eq!(applied(&g, bobs), "released");
    assert_eq!(applied(&g, alices), "");
    assert_eq!(open_posts(&g), 1);
    t.set(1_000 + 601);
    assert_eq!(
        g.release_crossings(&judge()).unwrap(),
        vec![(alices, "released")]
    );
    assert_eq!(open_posts(&g), 2);
}

#[test]
fn a_waiting_release_that_is_blocked_by_a_floor_is_still_blocked() {
    let (g, _) = world();
    g.admin_set_member_rate_limit(&admin(), "alice", Some((1, 600)))
        .unwrap();
    let id = g.request_crossing(&alice(), "vault", 1, "open").unwrap();
    g.admin_close_room(&admin(), "open", true).unwrap();
    allow(&g, id);
    assert_eq!(applied(&g, id), "blocked:stopped");
}

#[test]
fn a_release_adds_no_refusal_record_while_it_waits() {
    let (g, _) = world();
    g.admin_set_member_rate_limit(&admin(), "alice", Some((1, 600)))
        .unwrap();
    let id = g.request_crossing(&alice(), "vault", 1, "open").unwrap();
    let before = g.admin_refusals(&admin(), 50).unwrap().len();
    allow(&g, id);
    assert_eq!(g.admin_refusals(&admin(), 50).unwrap().len(), before);
}

#[test]
fn the_judge_drain_leaves_a_waiting_item_due_and_releases_the_next() {
    let (g, _) = world();
    g.admin_set_member_rate_limit(&admin(), "alice", Some((1, 600)))
        .unwrap();
    let alices = g.request_crossing(&alice(), "vault", 1, "open").unwrap();
    let bobs = bobs_crossing(&g, "other");
    crate::gateway::drain(&g.store, &Yes, 2_000).unwrap();
    let out = g.release_crossings(&judge()).unwrap();
    assert_eq!(out, vec![(bobs, "released")]);
    assert_eq!(applied(&g, alices), "");
}

/// A member's own limit holds many waiting items without a loop: one pass looks at each once.
#[test]
fn many_waiting_items_are_each_looked_at_once_and_none_is_released_twice() {
    let (g, t) = world();
    g.admin_set_member_rate_limit(&admin(), "alice", Some((1, 600)))
        .unwrap();
    let mut ids = Vec::new();
    for seq in 2..=6 {
        ids.push(g.request_crossing(&alice(), "vault", seq, "open").unwrap());
    }
    for id in &ids {
        allow(&g, *id);
    }
    assert_eq!(open_posts(&g), 0);
    assert!(g.release_crossings(&judge()).unwrap().is_empty());
    // the window opens: one release uses it, the other four wait again
    t.set(1_000 + 601);
    let out = g.release_crossings(&judge()).unwrap();
    assert_eq!(out, vec![(ids[0], "released")]);
    assert_eq!(open_posts(&g), 1);
    assert!(g.release_crossings(&judge()).unwrap().is_empty());
}

/// Fill `open` with `n` distinct posts by `who` so the room's burst limit is reached.
fn fill_open(g: &Gateway<SpyStore>, who: &Principal, n: usize) {
    for i in 0..n {
        g.post(who, "open", &format!("note {i}")).unwrap();
    }
}

#[test]
fn a_release_waits_out_the_burst_limit_of_the_room() {
    let (g, t) = world();
    let id = g.request_crossing(&alice(), "vault", 1, "open").unwrap();
    fill_open(&g, &alice(), crate::domain::budget::MAX_POSTS_PER_WINDOW);
    allow(&g, id);
    assert_eq!(applied(&g, id), "");
    assert_eq!(open_posts(&g), crate::domain::budget::MAX_POSTS_PER_WINDOW);
    assert!(g.release_crossings(&judge()).unwrap().is_empty());
    t.set(1_000 + crate::domain::budget::BURST_WINDOW_SECS + 1);
    assert_eq!(
        g.release_crossings(&judge()).unwrap(),
        vec![(id, "released")]
    );
    assert_eq!(
        open_posts(&g),
        crate::domain::budget::MAX_POSTS_PER_WINDOW + 1
    );
    assert!(g.release_crossings(&judge()).unwrap().is_empty());
}

#[test]
fn a_burst_in_one_room_does_not_hold_a_release_into_another() {
    let (g, _) = world();
    let to_open = g.request_crossing(&alice(), "vault", 1, "open").unwrap();
    let to_other = g.request_crossing(&alice(), "vault", 1, "other").unwrap();
    fill_open(&g, &alice(), crate::domain::budget::MAX_POSTS_PER_WINDOW);
    allow(&g, to_open);
    allow(&g, to_other);
    assert_eq!(applied(&g, to_open), "");
    assert_eq!(applied(&g, to_other), "released");
}

/// Judges that redact to a placeholder make identical released bodies normal, so a repeat is not refused.
#[test]
fn identical_released_bodies_are_still_released() {
    let (g, _) = world();
    let first = g.request_crossing(&alice(), "vault", 1, "open").unwrap();
    let second = g.request_crossing(&alice(), "vault", 2, "open").unwrap();
    g.review_verdict(&rev(), first, &Verdict::Redact("[redacted]".into()))
        .unwrap();
    g.review_verdict(&rev(), second, &Verdict::Redact("[redacted]".into()))
        .unwrap();
    assert_eq!(applied(&g, first), "released");
    assert_eq!(applied(&g, second), "released");
    assert_eq!(bodies(&g, "open"), vec!["[redacted]", "[redacted]"]);
}

// ---- #2528: a source room name the floors would refuse

fn crossed(g: &Gateway<SpyStore>, room: &str) -> crate::domain::Message {
    g.store.tail(room, 0, 10).unwrap().remove(0)
}

fn private_named(room: &str) -> (Gateway<SpyStore>, i64) {
    let (g, _) = timed();
    g.store
        .policy_set(&format!("label:{room}"), Some("private"), 100)
        .unwrap();
    g.admin_set_clearance(&admin(), "alice", "private").unwrap();
    g.admin_set_clearance(&admin(), "rev", "private").unwrap();
    g.admin_set_reviewer(&admin(), "rev", true).unwrap();
    g.join(&alice(), room).unwrap();
    g.join(&alice(), "open").unwrap();
    g.post(&alice(), room, "the plan is blue").unwrap();
    let id = g.request_crossing(&alice(), room, 1, "open").unwrap();
    (g, id)
}

#[test]
fn an_ordinary_source_name_is_still_named_in_the_handoff() {
    let (g, id) = private_named("vault");
    allow(&g, id);
    let m = crossed(&g, "open");
    assert_eq!(m.kind.as_deref(), Some("crossed"));
    assert_eq!(m.payload.as_deref(), Some("vault#1"));
}

#[test]
fn a_source_name_that_matches_a_private_term_is_released_without_it() {
    let (g, id) = private_named("acme-vault");
    g.admin_add_scrub_term(&admin(), "client", "acme").unwrap();
    allow(&g, id);
    assert_eq!(applied(&g, id), "released");
    let m = crossed(&g, "open");
    assert_eq!(m.body, "the plan is blue");
    assert_eq!(m.kind.as_deref(), Some("crossed"));
    assert_eq!(m.payload, None);
    // nothing about the source name is stored or shown with the message
    let log = format!("{:?}", g.store.tail("open", 0, 10).unwrap());
    assert!(!log.contains("acme"), "{log}");
    // the refusal records are not touched: nothing was refused
    assert!(g.admin_refusals(&admin(), 50).unwrap().is_empty());
}

#[test]
fn a_source_name_that_has_the_shape_of_a_credential_is_released_without_it() {
    let name = format!("ghp_{}", "a1".repeat(18));
    let (g, id) = private_named(&name);
    allow(&g, id);
    assert_eq!(applied(&g, id), "released");
    let m = crossed(&g, "open");
    assert_eq!(m.payload, None);
}

#[test]
fn a_source_name_that_carries_a_canary_is_released_without_it_and_pauses_nothing() {
    let (g, _) = private_named("vault");
    g.store
        .policy_set("canary:zq9marker", Some("marked"), 100)
        .unwrap();
    let room = "plan-zq9marker";
    g.store
        .policy_set(&format!("label:{room}"), Some("private"), 100)
        .unwrap();
    g.join(&alice(), room).unwrap();
    g.post(&alice(), room, "the plan is green").unwrap();
    let id = g.request_crossing(&alice(), room, 1, "open").unwrap();
    allow(&g, id);
    assert_eq!(applied(&g, id), "released");
    assert_eq!(g.store.room_state("open").unwrap(), None);
    assert_eq!(crossed(&g, "open").payload, None);
    assert!(g.admin_refusals(&admin(), 50).unwrap().is_empty());
}

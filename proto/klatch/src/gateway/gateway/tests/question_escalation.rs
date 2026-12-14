//! An unanswered addressed question escalates to the integrator or admin agent (#2767, owner answer Q4 of
//! 2026-12-13): after the quiet period it is addressed to the coordinators too, once, like an ask nobody took. Only
//! numbers and names are stored; nothing is posted, answered or promoted for anyone.

use super::*;
use crate::domain::{QUESTION_OPEN_SECS, QUESTION_QUIET_SECS, RouteKind};

const Q: &str = "question: @bob is the retry limit per host?";

fn who(name: &str) -> Principal {
    Principal::unattributed(name)
}

/// Room "r" with alice (asker), bob (addressee) and coord (the integrator).
fn with_coordinator() -> (Gateway<SpyStore>, Rc<std::cell::Cell<i64>>) {
    let (g, t) = timed();
    for m in ["alice", "bob", "coord"] {
        g.join(&who(m), "r").unwrap();
    }
    g.admin_set_integrator(&admin(), "coord", true).unwrap();
    (g, t)
}

fn outcomes(g: &Gateway<SpyStore>, seq: i64) -> Vec<String> {
    g.store.route_outcomes("r", seq).unwrap()
}

fn routed(g: &Gateway<SpyStore>, seq: i64) -> Vec<(String, RouteKind)> {
    g.ask_routes(&alice(), "r")
        .unwrap()
        .into_iter()
        .filter(|r| r.seq == seq)
        .map(|r| (r.member, r.kind))
        .collect()
}

#[test]
fn an_addressed_question_escalates_once_when_the_quiet_period_ends() {
    let (g, t) = with_coordinator();
    let seq = g.post(&alice(), "r", Q).unwrap().seq;
    t.set(t.get() + QUESTION_QUIET_SECS - 1);
    g.digest(&who("coord")).unwrap();
    assert!(outcomes(&g, seq).is_empty());
    t.set(t.get() + 1);
    g.digest(&who("coord")).unwrap();
    g.digest(&who("coord")).unwrap();
    g.stuck(&alice(), "r").unwrap();
    assert_eq!(
        routed(&g, seq),
        [("coord".to_string(), RouteKind::Coordinator)]
    );
    assert_eq!(outcomes(&g, seq), ["escalated"]);
}

#[test]
fn escalation_reaches_the_admin_agent_but_never_the_asker_or_the_addressee() {
    let (g, t) = with_coordinator();
    g.admin_set_integrator(&admin(), "bob", true).unwrap();
    g.join(&who("dana"), "r").unwrap();
    g.admin_set_admin_agent(&admin(), "dana", true).unwrap();
    let seq = g.post(&alice(), "r", Q).unwrap().seq;
    t.set(t.get() + QUESTION_QUIET_SECS);
    g.stuck(&alice(), "r").unwrap();
    let names: Vec<String> = routed(&g, seq).into_iter().map(|(m, _)| m).collect();
    assert_eq!(names, ["coord", "dana"]);
}

#[test]
fn a_topic_question_an_answered_one_and_an_old_one_do_not_escalate() {
    let (g, t) = with_coordinator();
    let topic = g
        .post(&alice(), "r", "question: topic:retries how many?")
        .unwrap()
        .seq;
    let answered = g.post(&alice(), "r", Q).unwrap().seq;
    g.post(&bob(), "r", &format!("answer to #{answered}: three"))
        .unwrap();
    t.set(t.get() + QUESTION_QUIET_SECS);
    g.stuck(&alice(), "r").unwrap();
    assert!(outcomes(&g, topic).is_empty());
    assert!(outcomes(&g, answered).is_empty());
    let old = g.post(&alice(), "r", Q).unwrap().seq;
    t.set(t.get() + QUESTION_OPEN_SECS);
    g.stuck(&alice(), "r").unwrap();
    assert!(outcomes(&g, old).is_empty());
}

#[test]
fn a_promoted_question_does_not_escalate() {
    let (g, t) = with_coordinator();
    let seq = g.post(&alice(), "r", Q).unwrap().seq;
    g.post(
        &alice(),
        "r",
        &format!("seeking: docs: write it down (from question #{seq})"),
    )
    .unwrap();
    t.set(t.get() + QUESTION_QUIET_SECS);
    g.stuck(&alice(), "r").unwrap();
    assert!(outcomes(&g, seq).is_empty());
}

#[test]
fn with_no_coordinator_it_is_recorded_as_unreached() {
    let (g, t) = timed();
    for m in ["alice", "bob"] {
        g.join(&who(m), "r").unwrap();
    }
    let seq = g.post(&alice(), "r", Q).unwrap().seq;
    t.set(t.get() + QUESTION_QUIET_SECS);
    g.stuck(&alice(), "r").unwrap();
    assert_eq!(outcomes(&g, seq), ["escalated"]);
    assert!(routed(&g, seq).is_empty());
}

#[test]
fn a_room_with_routing_off_does_not_escalate_questions() {
    let (g, t) = with_coordinator();
    g.admin_set_room_ask_routing(&admin(), "r", Some(false))
        .unwrap();
    let seq = g.post(&alice(), "r", Q).unwrap().seq;
    t.set(t.get() + QUESTION_QUIET_SECS);
    g.stuck(&alice(), "r").unwrap();
    assert!(outcomes(&g, seq).is_empty());
}

#[test]
fn an_escalated_question_is_not_an_ask_for_the_coordinator() {
    let (g, t) = with_coordinator();
    let seq = g.post(&alice(), "r", Q).unwrap().seq;
    t.set(t.get() + QUESTION_QUIET_SECS);
    g.stuck(&alice(), "r").unwrap();
    assert!(g.routed_asks("r", "coord").unwrap().is_empty());
    assert!(g.open_asks(&alice(), "r").unwrap().is_empty());
    assert_eq!(g.open_questions(&alice(), "r", false).unwrap()[0].seq, seq);
}

#[test]
fn an_escalated_question_wakes_a_muted_coordinator_once_and_the_digest_lists_it_once() {
    let (g, t) = with_coordinator();
    g.set_muted(&who("coord"), "r", true).unwrap();
    let seq = g.post(&alice(), "r", Q).unwrap().seq;
    g.digest(&who("coord")).unwrap();
    assert_eq!(g.wake_summary(&who("coord"), "r").unwrap(), (0, 0));
    t.set(t.get() + QUESTION_QUIET_SECS);
    assert_eq!(g.wake_summary(&who("coord"), "r").unwrap(), (1, seq));
    g.wake_mark(&who("coord"), "r").unwrap();
    assert_eq!(g.wake_summary(&who("coord"), "r").unwrap(), (0, 0));
    let d = g.digest(&who("coord")).unwrap();
    assert_eq!(d.rooms[0].questions.len(), 1);
    assert_eq!(d.rooms[0].questions[0].seq, seq);
    let again = g.digest(&who("coord")).unwrap();
    assert!(again.rooms.iter().all(|r| r.questions.is_empty()));
}

#[test]
fn an_answered_question_stops_being_listed_for_the_coordinator() {
    let (g, t) = with_coordinator();
    let seq = g.post(&alice(), "r", Q).unwrap().seq;
    t.set(t.get() + QUESTION_QUIET_SECS);
    g.stuck(&alice(), "r").unwrap();
    g.post(&bob(), "r", &format!("answer to #{seq}: per host"))
        .unwrap();
    let d = g.digest(&who("coord")).unwrap();
    assert!(d.rooms.iter().all(|r| r.questions.is_empty()));
    assert_eq!(g.wake_summary(&who("coord"), "r").unwrap(), (0, 0));
}

#[test]
fn a_coordinator_that_cannot_read_a_sealed_room_is_not_escalated_to() {
    let (g, t) = with_coordinator();
    g.admin_set_clearance(&admin(), "alice", "internal")
        .unwrap();
    g.admin_set_clearance(&admin(), "bob", "internal").unwrap();
    g.admin_set_room_label(&admin(), "r", "internal").unwrap();
    let seq = g.post(&alice(), "r", Q).unwrap().seq;
    t.set(t.get() + QUESTION_QUIET_SECS);
    g.stuck(&alice(), "r").unwrap();
    assert_eq!(outcomes(&g, seq), ["escalated"]);
    assert!(routed(&g, seq).is_empty());
}

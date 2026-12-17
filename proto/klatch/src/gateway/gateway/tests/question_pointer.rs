//! The session start digest points at open questions from others without carrying their text (#2767, owner decision
//! of 2026-12-15): a question exists, who asked it and its number; the text stays data, read on demand.

use super::*;

const Q: &str = "question: @bob is the retry limit per host?";

#[test]
fn the_session_start_digest_points_at_open_questions_from_others_only() {
    let g = open();
    g.join(&alice(), "r").unwrap();
    g.join(&bob(), "r").unwrap();
    let theirs = g
        .post(&bob(), "r", "question: how is x built?")
        .unwrap()
        .seq;
    g.post(&alice(), "r", "question: my own?").unwrap();
    // read already, so the digest has no message line for it and points at it instead
    g.read(&alice(), "r", true).unwrap();
    let d = g.digest_with(&alice(), true).unwrap();
    let p = &d.rooms[0].open_questions;
    assert_eq!(p.len(), 1, "{p:?}");
    assert_eq!((p[0].seq, p[0].sender.as_str()), (theirs, "bob"));
}

#[test]
fn a_plain_digest_does_not_list_them() {
    let g = open();
    g.join(&alice(), "r").unwrap();
    g.join(&bob(), "r").unwrap();
    g.post(&bob(), "r", Q).unwrap();
    g.read(&alice(), "r", true).unwrap();
    let d = g.digest(&alice()).unwrap();
    assert!(d.rooms.iter().all(|r| r.open_questions.is_empty()));
}

#[test]
fn an_answered_question_is_not_pointed_at() {
    let g = open();
    g.join(&alice(), "r").unwrap();
    g.join(&bob(), "r").unwrap();
    let seq = g.post(&bob(), "r", Q).unwrap().seq;
    g.post(&alice(), "r", &format!("answer to #{seq}: per host"))
        .unwrap();
    g.read(&alice(), "r", true).unwrap();
    let d = g.digest_with(&alice(), true).unwrap();
    assert!(d.rooms[0].open_questions.is_empty());
}

#[test]
fn a_question_among_the_messages_is_not_pointed_at_twice() {
    let g = open();
    g.join(&alice(), "r").unwrap();
    g.join(&bob(), "r").unwrap();
    g.post(&bob(), "r", Q).unwrap();
    let d = g.digest_with(&alice(), true).unwrap();
    assert_eq!(d.rooms[0].messages.len(), 1);
    assert!(d.rooms[0].open_questions.is_empty());
}

/// bob asks alice; the question is the only message.
fn asked_of_alice() -> (Gateway<SpyStore>, i64) {
    let g = open();
    g.join(&alice(), "r").unwrap();
    g.join(&bob(), "r").unwrap();
    let seq = g
        .post(&bob(), "r", "question: @alice is the retry limit per host?")
        .unwrap()
        .seq;
    (g, seq)
}

fn addressed(d: &Digest) -> Vec<(i64, String)> {
    d.rooms
        .iter()
        .flat_map(|r| &r.addressed_questions)
        .map(|q| (q.seq, q.sender.clone()))
        .collect()
}

#[test]
fn the_addressee_is_pointed_at_a_question_it_already_read_once_and_again_at_a_session_start() {
    let (g, seq) = asked_of_alice();
    g.read(&alice(), "r", true).unwrap();
    let want = [(seq, "bob".to_string())];
    assert_eq!(addressed(&g.digest(&alice()).unwrap()), want);
    assert!(addressed(&g.digest(&alice()).unwrap()).is_empty());
    let start = g.digest_with(&alice(), true).unwrap();
    assert_eq!(addressed(&start), want);
    assert!(
        start.rooms[0].open_questions.is_empty(),
        "one line, not two"
    );
}

#[test]
fn a_delivered_question_message_is_its_own_line() {
    let (g, seq) = asked_of_alice();
    let first = g.digest(&alice()).unwrap();
    assert_eq!(first.rooms[0].messages.len(), 1);
    assert!(addressed(&first).is_empty());
    assert!(addressed(&g.digest(&alice()).unwrap()).is_empty());
    let start = g.digest_with(&alice(), true).unwrap();
    assert_eq!(addressed(&start), [(seq, "bob".to_string())]);
}

#[test]
fn an_answered_question_is_no_longer_pointed_at_the_addressee() {
    let (g, seq) = asked_of_alice();
    g.post(&alice(), "r", &format!("answer to #{seq}: per host"))
        .unwrap();
    g.read(&alice(), "r", true).unwrap();
    assert!(addressed(&g.digest_with(&alice(), true).unwrap()).is_empty());
}

#[test]
fn only_the_addressee_gets_the_addressed_line() {
    let (g, _) = asked_of_alice();
    g.join(&Principal::unattributed("carol"), "r").unwrap();
    let carol = Principal::unattributed("carol");
    g.read(&carol, "r", true).unwrap();
    let d = g.digest_with(&carol, true).unwrap();
    assert!(addressed(&d).is_empty());
    assert_eq!(d.rooms[0].open_questions.len(), 1);
}

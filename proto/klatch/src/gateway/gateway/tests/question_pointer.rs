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

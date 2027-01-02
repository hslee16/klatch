//! The words of an ended ask are kept apart, so that the open asks of a room are read without its history of closed
//! ones (#2973). The rule of what ended is the domain's; these pin that reading through the stored state never says
//! something else than reading every word.

use super::*;
use crate::domain::{
    ASK_WORDS, Attribution, OpenAsk, QUESTION_WORDS, RouteKind, open_asks, open_questions,
};
use crate::keys::{Key, LabelKeys};
use crate::store::{ImportStore as _, NewMessage};

fn say(s: &SqliteStore, who: &str, label: &str, body: &str) -> i64 {
    s.post_as(
        &NewMessage::new(("r", who), Attribution::Unattributed, label, body),
        1,
    )
    .unwrap()
    .seq
}

fn post(s: &SqliteStore, who: &str, body: &str) -> i64 {
    say(s, who, "public", body)
}

/// The open ask numbers through the stored state, checked against a fold of every word of the room.
fn open(s: &SqliteStore) -> Vec<i64> {
    let seqs = |asks: Vec<OpenAsk>| asks.into_iter().map(|a| a.seq).collect::<Vec<_>>();
    let all = seqs(open_asks(&s.words("r", &ASK_WORDS).unwrap(), &[]));
    let stored = seqs(open_asks(&s.open_ask_words("r").unwrap(), &[]));
    assert_eq!(stored, all, "the stored state and the history disagree");
    stored
}

fn read(s: &SqliteStore) -> Vec<String> {
    s.open_ask_words("r")
        .unwrap()
        .into_iter()
        .map(|m| m.body)
        .collect()
}

#[test]
fn the_words_of_an_ended_ask_are_not_read_and_those_of_an_open_one_are() {
    let s = store();
    let a = post(&s, "ann", "seeking: a");
    let b = post(&s, "ann", "seeking: b");
    post(&s, "bob", &format!("need-info #{a}: which?"));
    post(&s, "bob", &format!("answer to #{a}: this"));
    post(&s, "ann", &format!("info #{a}: late"));
    post(&s, "bob", &format!("partial #{b}: half"));
    assert_eq!(open(&s), [b]);
    assert_eq!(read(&s), ["seeking: b", &format!("partial #{b}: half")]);
}

#[test]
fn a_reopened_ask_is_read_again_until_it_ends_again() {
    let s = store();
    let a = post(&s, "ann", "seeking: a");
    post(&s, "ann", &format!("closed #{a} ok"));
    assert!(read(&s).is_empty());
    post(&s, "bob", &format!("reopen #{a}: not yours to reopen"));
    assert!(read(&s).is_empty());
    post(&s, "ann", &format!("reopen #{a}: no"));
    assert_eq!(open(&s), [a]);
    assert_eq!(read(&s).len(), 4, "every word of the reopened ask");
    post(&s, "bob", &format!("answer to #{a}: now"));
    assert!(open(&s).is_empty() && read(&s).is_empty());
}

#[test]
fn a_review_ask_its_asker_closes_stays() {
    let s = store();
    let a = post(&s, "ann", "seeking: review: PR #1");
    post(&s, "ann", &format!("closed #{a} ok"));
    assert_eq!(open(&s), [a]);
    post(&s, "bob", &format!("closed #{a} ok"));
    assert!(open(&s).is_empty() && read(&s).is_empty());
}

fn sealed_store() -> SqliteStore {
    let s = keyed_store();
    s.policy_set("sealed:secret", Some("1"), 1).unwrap();
    s
}

fn keyed_store() -> SqliteStore {
    let s = store();
    s.set_label_keys(LabelKeys::new().with("secret", Key::from_bytes([7; 32])));
    s
}

#[test]
fn a_sealed_reopen_is_seen_by_the_holder_of_the_key() {
    let s = sealed_store();
    let a = post(&s, "ann", "seeking: a");
    post(&s, "ann", &format!("closed #{a} ok"));
    say(&s, "ann", "secret", &format!("reopen #{a}: no"));
    assert_eq!(open(&s), [a]);
    // a later word on the ask does not settle it again while that reopen may be there
    post(&s, "bob", &format!("partial #{a}: half"));
    assert_eq!(open(&s), [a]);
}

#[test]
fn a_sealed_close_does_not_settle_an_ask_others_cannot_see_closed() {
    let s = sealed_store();
    let a = post(&s, "ann", "seeking: a");
    say(&s, "ann", "secret", &format!("closed #{a} ok"));
    assert!(open(&s).is_empty());
    assert_eq!(
        read(&s).len(),
        2,
        "not settled: a keyless reader sees it open"
    );
}

#[test]
fn sealing_a_label_over_a_close_takes_the_stored_state_back() {
    let s = keyed_store();
    let a = post(&s, "ann", "seeking: a");
    say(&s, "ann", "secret", &format!("closed #{a} ok"));
    assert!(read(&s).is_empty());
    s.policy_set("sealed:secret", Some("1"), 1).unwrap();
    s.mark_sealed_converting("secret", 2).unwrap();
    assert_eq!(read(&s).len(), 2);
}

#[test]
fn an_imported_close_settles_the_ask() {
    let from = store();
    let a = post(&from, "ann", "seeking: a");
    post(&from, "ann", &format!("closed #{a} ok"));
    let s = store();
    s.import_messages("r", &from.tail("r", 0, 10).unwrap())
        .unwrap();
    assert!(open(&s).is_empty() && read(&s).is_empty());
}

#[test]
fn a_history_of_closed_asks_is_not_read() {
    let s = store();
    for _ in 0..300 {
        let a = post(&s, "ann", "seeking: a");
        post(&s, "bob", &format!("answer to #{a}: this"));
    }
    let a = post(&s, "ann", "seeking: the open one");
    assert_eq!(open(&s), [a]);
    assert_eq!(read(&s).len(), 1);
}

/// The open and promoted questions through the stored state, checked against a fold of every word of the room.
fn questions(s: &SqliteStore) -> Vec<(i64, Option<i64>)> {
    let fold = |words: Vec<crate::domain::Message>| {
        open_questions(&words, 2, true)
            .into_iter()
            .map(|q| (q.seq, q.promoted_to))
            .collect::<Vec<_>>()
    };
    let all = fold(s.words("r", &QUESTION_WORDS).unwrap());
    let stored = fold(s.question_words("r").unwrap());
    assert_eq!(stored, all, "the stored state and the history disagree");
    stored
}

#[test]
fn a_room_with_no_question_reads_no_word_for_its_questions() {
    let s = store();
    let a = post(&s, "ann", "seeking: a");
    post(&s, "bob", &format!("answer to #{a}: this"));
    post(&s, "ann", "seeking: b");
    assert!(questions(&s).is_empty());
    assert!(s.question_words("r").unwrap().is_empty());
}

#[test]
fn the_questions_are_read_without_ended_asks_but_with_one_that_promoted_a_question() {
    let s = store();
    let a = post(&s, "ann", "seeking: a");
    post(&s, "bob", &format!("answer to #{a}: this"));
    let q = post(&s, "ann", "question: why?");
    let p = post(&s, "ann", &format!("seeking: why (from question #{q})"));
    post(&s, "bob", &format!("answer to #{p}: because"));
    assert_eq!(questions(&s), [(q, Some(p))]);
    let read: Vec<i64> = s
        .question_words("r")
        .unwrap()
        .iter()
        .map(|m| m.seq)
        .collect();
    assert_eq!(read, [q, p], "the ended ask and the answers are left out");
}

#[test]
fn the_routes_a_hook_reads_are_those_of_asks_that_have_not_ended() {
    let s = store();
    let a = post(&s, "ann", "seeking: a");
    let b = post(&s, "ann", "seeking: b");
    for seq in [a, b] {
        assert!(
            s.route_ask("r", seq, &[("bob".into(), RouteKind::Capable)], 1)
                .unwrap()
        );
    }
    post(&s, "ann", &format!("closed #{a} ok"));
    // a hook reads one member's routes, so those of others are not read for it
    s.add_ask_routes("r", b, &[("cat".into(), RouteKind::Coordinator)], 2)
        .unwrap();
    assert!(
        s.open_ask_routes("r", "bob")
            .unwrap()
            .iter()
            .all(|r| r.member == "bob")
    );
    assert_eq!(s.open_ask_routes("r", "cat").unwrap().len(), 1);
    let routed = || {
        let routes: Vec<i64> = s
            .open_ask_routes("r", "bob")
            .unwrap()
            .iter()
            .map(|r| r.seq)
            .collect();
        let events: Vec<i64> = s
            .open_route_events("r")
            .unwrap()
            .iter()
            .map(|e| e.0)
            .collect();
        (routes, events)
    };
    assert_eq!(routed(), (vec![b], vec![b]));
    assert_eq!(s.ask_routes("r").unwrap().len(), 3, "the record keeps them");
    post(&s, "ann", &format!("reopen #{a}: no"));
    assert_eq!(routed(), (vec![a, b], vec![a, b]));
}

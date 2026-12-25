//! `record_user_decision` (#3253): only an open `decision:` ask takes one, and no member can post the kind itself.
use super::*;
use crate::domain::USER_DECISION_KIND;
use crate::gateway::{Decided, Handoff, HistoryRange};

fn ask(g: &Gateway<impl Store>, body: &str) -> i64 {
    g.post_labeled(&bob(), ("lobby", body, None)).unwrap().seq
}

#[test]
fn an_open_decision_ask_takes_the_users_words_and_marks_them() {
    let g = open();
    let n = ask(&g, "seeking: decision: A or B?");
    g.join(&alice(), "lobby").unwrap();
    assert_eq!(
        g.record_user_decision(&alice(), n, "A").unwrap(),
        Decided::In("lobby".into())
    );
    let h = g
        .history(&alice(), "lobby", HistoryRange::default())
        .unwrap();
    let last = h.messages.last().unwrap();
    assert_eq!(last.kind.as_deref(), Some(USER_DECISION_KIND));
    assert_eq!(last.payload.as_deref(), Some("A"));
    assert!(
        last.body.starts_with(&format!("answer to #{n}: ")),
        "{}",
        last.body
    );
    assert!(last.handoff_mark().contains("from a user prompt"));
}

#[test]
fn another_ask_a_closed_one_and_no_ask_take_nothing() {
    let g = open();
    let review = ask(&g, "seeking: review: PR 1");
    let closed = ask(&g, "seeking: decision: x?");
    g.post_labeled(&bob(), ("lobby", &format!("closed #{closed} ok"), None))
        .unwrap();
    g.join(&alice(), "lobby").unwrap();
    for n in [review, closed, 999] {
        assert_eq!(
            g.record_user_decision(&alice(), n, "yes").unwrap(),
            Decided::NotOpen,
            "#{n}"
        );
    }
}

#[test]
fn a_member_cannot_post_the_kind_and_a_credentialed_one_records_nothing() {
    let g = open();
    let n = ask(&g, "seeking: decision: x?");
    let forged = Handoff {
        kind: USER_DECISION_KIND,
        payload: Some("yes"),
    };
    assert!(
        g.post_handoff(&alice(), ("lobby", "answer to #1: yes", None), &forged)
            .is_err()
    );
    let worker = Principal::verified("bob");
    assert_eq!(
        g.record_user_decision(&worker, n, "yes").unwrap(),
        Decided::NotOpen
    );
}

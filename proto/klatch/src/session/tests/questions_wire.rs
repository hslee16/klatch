//! The `questions` wire method (#2767): the room's open questions, the same read as `klatch questions`.

use super::*;
use crate::gateway::Clock;
use std::cell::Cell;
use std::rc::Rc;

struct Ticking(Rc<Cell<i64>>);

impl Clock for Ticking {
    fn now(&self) -> i64 {
        self.0.get()
    }
}

fn timed() -> (Gateway<SqliteStore>, Rc<Cell<i64>>) {
    let t = Rc::new(Cell::new(1_000));
    let store = SqliteStore::open_in_memory().unwrap();
    (Gateway::new(store, Ticking(t.clone()), AllowAll), t)
}

fn post(g: &Gateway<SqliteStore>, who: &Principal, params: Value) -> i64 {
    let f = run(g, who, &[req("p", "post", params)]);
    response(&f, "p").1.unwrap()["seq"].as_i64().unwrap()
}

fn say(g: &Gateway<SqliteStore>, who: &Principal, body: &str) -> i64 {
    post(g, who, json!({"room":"r","body":body}))
}

fn call(
    g: &Gateway<SqliteStore>,
    who: &Principal,
    params: Value,
) -> (bool, Option<Value>, Option<(String, String)>) {
    response(&run(g, who, &[req("q", "questions", params)]), "q")
}

fn listed(g: &Gateway<SqliteStore>, who: &Principal, params: Value) -> Vec<Value> {
    let (ok, result, err) = call(g, who, params);
    assert!(ok, "{err:?}");
    result.unwrap()["questions"].as_array().unwrap().clone()
}

#[test]
fn a_question_is_listed_with_its_parts_and_unanswered_ones_come_first() {
    let (g, t) = timed();
    say(&g, &bob(), "hello");
    let old = say(&g, &alice(), "question: @bob topic:schema is it 56?");
    t.set(1_600);
    let new = say(&g, &alice(), "question: and this one?");
    let q = listed(&g, &bob(), json!({"room":"r"}));
    assert_eq!(
        q[0],
        json!({
            "seq": old, "sender": "alice", "text": "is it 56?", "ts": 1_000, "to": "bob",
            "topic": "schema", "unanswered": true, "addressee_gone": false, "promoted_to": null,
            "refs": [],
        })
    );
    assert_eq!(q[1]["seq"], new);
    assert_eq!(q[1]["unanswered"], false);
    assert_eq!(q[1]["to"], Value::Null);
    assert_eq!(q[1]["topic"], Value::Null);
}

#[test]
fn refs_come_with_the_question() {
    let (g, _t) = timed();
    post(
        &g,
        &alice(),
        json!({"room":"r","body":"question: which?","refs":[{"kind":"pr","value":"#7"}]}),
    );
    let q = listed(&g, &alice(), json!({"room":"r"}));
    assert_eq!(q[0]["refs"], json!([{"kind":"pr","value":"#7"}]));
}

#[test]
fn an_answer_ends_it_and_all_keeps_the_promoted_and_the_old_ones() {
    let (g, t) = timed();
    let answered = say(&g, &alice(), "question: one?");
    let promoted = say(&g, &alice(), "question: two?");
    say(&g, &bob(), &format!("answer to #{answered}: yes"));
    let ask = say(
        &g,
        &alice(),
        &format!("seeking: review: do two (from question #{promoted})"),
    );
    assert!(listed(&g, &alice(), json!({"room":"r"})).is_empty());
    let all = listed(&g, &alice(), json!({"room":"r","all":true}));
    assert_eq!(all.len(), 1, "{all:?}");
    assert_eq!(all[0]["promoted_to"], ask);
    let old = say(&g, &alice(), "question: three?");
    t.set(1_000 + 86_400);
    assert!(listed(&g, &alice(), json!({"room":"r"})).is_empty());
    let all = listed(&g, &alice(), json!({"room":"r","all":true}));
    assert!(all.iter().any(|q| q["seq"] == old), "{all:?}");
}

#[test]
fn an_addressee_that_said_done_is_marked_gone() {
    let (g, _t) = timed();
    say(&g, &bob(), "hello");
    say(&g, &alice(), "question: @bob still there?");
    let f = run(
        &g,
        &bob(),
        &[req("s", "status", json!({"room":"r","status":"done"}))],
    );
    assert!(response(&f, "s").0);
    let q = listed(&g, &alice(), json!({"room":"r"}));
    assert_eq!(q[0]["addressee_gone"], true);
}

#[test]
fn the_caller_is_the_transports_and_bad_params_are_rejected() {
    let (g, _t) = timed();
    say(&g, &alice(), "question: one?");
    // a member param has no effect
    assert_eq!(
        listed(&g, &bob(), json!({"room":"r","member":"alice"})).len(),
        1
    );
    for bad in [json!({}), json!({"room":"r","all":"yes"})] {
        let (ok, _, err) = call(&g, &alice(), bad);
        assert!(!ok);
        assert_eq!(err.unwrap().0, "invalid_params");
    }
    assert!(!call(&g, &Principal::unattributed(""), json!({"room":"r"})).0);
}

#[test]
fn a_room_above_the_callers_clearance_is_refused_with_no_text() {
    let (g, _t) = timed();
    say(&g, &alice(), "question: SECRET-WORDING?");
    g.admin_set_room_label(&Principal::unattributed("admin"), "r", "internal")
        .unwrap();
    let f = run(&g, &bob(), &[req("q", "questions", json!({"room":"r"}))]);
    let (ok, result, err) = response(&f, "q");
    assert!(!ok && result.is_none());
    assert_eq!(err.unwrap().0, "refused");
    assert!(!format!("{f:?}").contains("SECRET"), "{f:?}");
}

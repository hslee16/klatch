//! `find` over the wire (#2853): what `klatch find` shows, for the connection's own member only, and nothing `history`
//! would not show that member.

use super::*;
use crate::domain::budget::{FIND_MAX_BYTES, FIND_MAX_MESSAGES, FIND_MAX_TEXT_BYTES};

type World = Gateway<SqliteStore>;

fn call(
    g: &World,
    who: &Principal,
    method: &str,
    params: Value,
) -> std::result::Result<Value, (String, String)> {
    let f = run(g, who, &[req("s", method, params)]);
    let (ok, result, err) = response(&f, "s");
    if ok {
        Ok(result.unwrap())
    } else {
        Err(err.unwrap())
    }
}

fn post(g: &World, who: &Principal, room: &str, body: &str) {
    call(g, who, "post", json!({"room": room, "body": body})).unwrap();
}

fn find(
    g: &World,
    who: &Principal,
    room: &str,
    text: &str,
) -> std::result::Result<Value, (String, String)> {
    call(g, who, "find", json!({"room": room, "text": text}))
}

fn lines(v: &Value) -> Vec<String> {
    v["matches"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l.as_str().unwrap().to_string())
        .collect()
}

fn answered(g: &World, room: &str, ask: &str, answer: &str) {
    post(g, &alice(), room, &format!("seeking: {ask}"));
    let head = g.head(&alice(), room).unwrap();
    post(g, &bob(), room, &format!("answer to #{head}: {answer}"));
}

#[test]
fn find_returns_the_answered_ask_with_its_answer_and_moves_nothing() {
    let g = gateway();
    answered(&g, "r", "which port is used", "7878");
    post(&g, &alice(), "r", "seeking: which port is unanswered");
    let got = find(&g, &carol(), "r", "which port").unwrap();
    assert_eq!(
        lines(&got),
        ["#1 alice [substring] answered by bob (#2): which port is used => 7878"]
    );
    assert_eq!(got["more"], 0);
    assert!(got.get("from").is_none());
    let unread = call(&g, &carol(), "read", json!({"room": "r", "peek": true})).unwrap();
    assert_eq!(unread["messages"].as_array().unwrap().len(), 3);
}

#[test]
fn find_counts_what_it_does_not_show() {
    let g = gateway();
    for n in 0..13 {
        answered(&g, "r", &format!("widget number {n}"), "yes");
    }
    let got = find(&g, &carol(), "r", "widget number").unwrap();
    assert_eq!(lines(&got).len(), 10);
    assert_eq!(got["more"], 3);
}

/// The same member, the same visibility: a room `history` refuses, `find` refuses with the same code and no text.
#[test]
fn find_is_refused_wherever_history_is() {
    let g = gateway();
    answered(&g, "vault", "the secret plan", "hidden-answer");
    call(
        &g,
        &alice(),
        "dm",
        json!({"to": "bob", "body": "seeking: a private thing"}),
    )
    .unwrap();
    post(&g, &bob(), "dm.alice.bob", "answer to #1: private-answer");
    g.admin_set_room_label(&Principal::unattributed("launcher"), "vault", "private")
        .unwrap();
    for (room, text) in [("vault", "secret plan"), ("dm.alice.bob", "private thing")] {
        let history = call(&g, &carol(), "history", json!({"room": room})).unwrap_err();
        let found = find(&g, &carol(), room, text).unwrap_err();
        assert_eq!(found, history);
        assert!(!found.1.contains("-answer"), "{found:?}");
    }
    assert_eq!(
        lines(&find(&g, &alice(), "dm.alice.bob", "private thing").unwrap()).len(),
        1
    );
}

#[test]
fn find_takes_no_member_and_bounds_its_text() {
    let g = gateway();
    for params in [
        json!({"room": "r", "text": "x", "member": "alice"}),
        json!({"room": "r", "text": "x", "as": "alice"}),
        json!({"room": "r"}),
    ] {
        let e = call(&g, &carol(), "find", params).unwrap_err();
        assert_eq!(e.0, "invalid_params", "{e:?}");
    }
    for text in ["  ".to_string(), "w".repeat(FIND_MAX_TEXT_BYTES + 1)] {
        let e = find(&g, &carol(), "r", &text).unwrap_err();
        assert_eq!(e.0, "invalid", "{e:?}");
        assert!(!e.1.contains("wwww"), "the text is not echoed: {e:?}");
    }
    find(&g, &carol(), "r", &"w".repeat(FIND_MAX_TEXT_BYTES)).unwrap();
}

#[test]
fn a_huge_answer_is_cut_to_the_byte_bound_and_the_rest_counted() {
    let g = gateway();
    for n in 0..3 {
        answered(&g, "r", &format!("widget {n} size"), &"\"é".repeat(9_000));
    }
    let got = find(&g, &carol(), "r", "size").unwrap();
    let shown = lines(&got);
    assert!(got["matches"].to_string().len() <= FIND_MAX_BYTES + 2);
    assert!(shown[0].contains("[cut, "), "{}", &shown[0][..200]);
    assert_eq!(shown.len() as u64 + got["more"].as_u64().unwrap(), 3);
}

#[test]
fn a_long_room_says_how_far_back_it_looked() {
    // straight into the store: the receiver budget would refuse this many posts by one member
    let store = SqliteStore::open_in_memory().unwrap();
    let append = |sender: &str, body: &str| {
        let who = crate::domain::Attribution::Unattributed;
        store
            .post_as(&NewMessage::new(("r", sender), who, "public", body), 1_000)
            .unwrap();
    };
    append("alice", "seeking: an old widget question");
    append("bob", "answer to #1: old");
    for n in 0..FIND_MAX_MESSAGES {
        append("alice", &format!("filler {n}"));
    }
    let g = Gateway::new(store, FixedClock(1_000), AllowAll);
    let got = find(&g, &carol(), "r", "old widget").unwrap();
    assert!(lines(&got).is_empty());
    assert_eq!(got["searched"], FIND_MAX_MESSAGES);
    assert_eq!(got["from"], 3);
}

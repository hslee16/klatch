//! The seen-state of a filtered or peeking `wait` over the wire (#2853): `read` with `unseen` and `wait_seen`, for the
//! connection's own member only.

use super::*;
use crate::gateway::SystemClock;

type World = Gateway<SqliteStore>;

fn world() -> World {
    let g = Gateway::new(
        SqliteStore::open_in_memory().unwrap(),
        SystemClock,
        AllowAll,
    );
    for who in [alice(), bob(), carol()] {
        call(&g, &who, "join", json!({"room": "r"})).unwrap();
    }
    g
}

fn call(
    g: &World,
    who: &Principal,
    method: &str,
    params: Value,
) -> std::result::Result<Value, String> {
    let f = run(g, who, &[req("s", method, params)]);
    let (ok, result, err) = response(&f, "s");
    if ok {
        Ok(result.unwrap())
    } else {
        Err(err.unwrap().0)
    }
}

fn post(g: &World, who: &Principal, body: &str) {
    call(g, who, "post", json!({"room": "r", "body": body})).unwrap();
}

fn seqs(g: &World, who: &Principal, params: Value) -> Vec<i64> {
    call(g, who, "read", params).unwrap()["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["seq"].as_i64().unwrap())
        .collect()
}

fn unseen(g: &World, who: &Principal) -> Vec<i64> {
    seqs(g, who, json!({"room": "r", "peek": true, "unseen": true}))
}

fn unread(g: &World, who: &Principal) -> Vec<i64> {
    seqs(g, who, json!({"room": "r", "peek": true}))
}

#[test]
fn marking_seen_hides_from_the_callers_own_wait_only_and_leaves_it_unread() {
    let g = world();
    post(&g, &alice(), "one");
    post(&g, &alice(), "two");
    post(&g, &alice(), "three");
    assert_eq!(unseen(&g, &bob()), [1, 2, 3]);
    call(&g, &bob(), "wait_seen", json!({"room": "r", "seqs": [2]})).unwrap();
    assert_eq!(unseen(&g, &bob()), [1, 3]);
    assert_eq!(unread(&g, &bob()), [1, 2, 3]);
    assert_eq!(unseen(&g, &carol()), [1, 2, 3]);
}

#[test]
fn a_seq_that_does_not_exist_yet_hides_nothing_later() {
    let g = world();
    post(&g, &alice(), "one");
    call(
        &g,
        &bob(),
        "wait_seen",
        json!({"room": "r", "seqs": [2, 3, i64::MAX, -1]}),
    )
    .unwrap();
    post(&g, &alice(), "two");
    assert_eq!(unseen(&g, &bob()), [1, 2]);
}

#[test]
fn a_wait_look_is_bounded_and_says_how_many_it_left_out() {
    let g = world();
    for n in 0..5 {
        post(&g, &alice(), &format!("m{n}"));
    }
    let r = call(
        &g,
        &bob(),
        "read",
        json!({"room": "r", "peek": true, "unseen": true, "max_messages": 2}),
    )
    .unwrap();
    assert_eq!(r["messages"].as_array().unwrap().len(), 2);
    assert_eq!(r["omitted"], 3);
}

#[test]
fn neither_takes_a_member_and_an_unseen_look_never_consumes() {
    let g = world();
    let bad = [
        (
            "wait_seen",
            json!({"room": "r", "seqs": [1], "member": "carol"}),
        ),
        ("wait_seen", json!({"room": "r"})),
    ];
    for (method, params) in bad {
        assert_eq!(
            call(&g, &bob(), method, params.clone()).unwrap_err(),
            "invalid_params",
            "{method} {params}"
        );
    }
    let consuming = json!({"room": "r", "unseen": true});
    assert_eq!(call(&g, &bob(), "read", consuming).unwrap_err(), "invalid");
}

#[test]
fn an_oversize_list_of_seqs_is_refused() {
    let g = world();
    let many: Vec<i64> = (1..=crate::domain::budget::WAIT_SEEN_MAX_SEQS as i64 + 1).collect();
    assert_eq!(
        call(&g, &bob(), "wait_seen", json!({"room": "r", "seqs": many})).unwrap_err(),
        "invalid"
    );
}

#[test]
fn another_pairs_direct_messages_can_be_neither_looked_at_nor_marked() {
    let g = world();
    let dm = call(&g, &alice(), "dm", json!({"to": "bob", "body": "private"})).unwrap();
    let room = dm["room"].as_str().unwrap().to_string();
    for (method, params) in [
        ("read", json!({"room": room, "peek": true, "unseen": true})),
        ("wait_seen", json!({"room": room, "seqs": [1]})),
    ] {
        assert!(call(&g, &carol(), method, params).is_err(), "{method}");
    }
    let look = json!({"room": room, "peek": true, "unseen": true});
    assert_eq!(seqs(&g, &bob(), look), [1]);
}

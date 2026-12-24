//! #3066: `klatch stats --me` shows a member its own counters and nothing about anyone else or any message text.
mod common;

use common::*;

fn setup(h: &Home) {
    h.ok("alice", &["join", "lobby"]);
    h.ok("bob", &["join", "lobby"]);
    h.ok(
        "bob",
        &["ask", "lobby", "review: PR 12 SECRET-ASK-TEXT @alice"],
    );
    h.ok("alice", &["claim", "lobby", "src/a.rs"]);
}

#[test]
fn a_member_sees_what_it_owes_and_holds_and_no_text() {
    let h = Home::new();
    setup(&h);
    let out = h.ok("alice", &["stats", "--me"]);
    assert!(out.contains("owed 1"), "{out}");
    assert!(out.contains("claims held 1"), "{out}");
    assert!(!out.contains("SECRET") && !out.contains("bob"), "{out}");
}

#[test]
fn the_asker_sees_its_open_ask_as_opened_and_owes_nothing() {
    let h = Home::new();
    setup(&h);
    let v: serde_json::Value =
        serde_json::from_str(&h.ok("bob", &["stats", "--me", "--json"])).unwrap();
    assert_eq!(v["member"], "bob", "{v}");
    assert_eq!(v["rooms"][0]["owed"], 0, "{v}");
    assert_eq!(v["rooms"][0]["opened"], 1, "{v}");
}

#[test]
fn stats_without_me_says_what_to_run() {
    let h = Home::new();
    setup(&h);
    let text = h.fail("alice", &["stats"]);
    assert!(text.contains("stats --me"), "{text}");
}

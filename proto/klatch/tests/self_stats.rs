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
fn stats_without_a_room_or_me_says_what_to_run() {
    let h = Home::new();
    setup(&h);
    let text = h.fail("alice", &["stats"]);
    assert!(
        text.contains("stats --me") && text.contains("stats ROOM"),
        "{text}"
    );
}

// the room tier (#3058)

#[test]
fn a_member_reads_the_counts_of_its_room_and_no_text() {
    let h = Home::new();
    setup(&h);
    h.ok("alice", &["post", "lobby", "plain words SECRET-BODY-3058"]);
    let out = h.ok("bob", &["stats", "lobby"]);
    assert!(out.contains("room lobby"), "{out}");
    assert!(out.contains("messages: 2"), "{out}");
    assert!(out.contains("asks: 1 opened"), "{out}");
    assert!(!out.contains("SECRET"), "{out}");
}

#[test]
fn the_room_view_is_json_on_request() {
    let h = Home::new();
    setup(&h);
    let v: serde_json::Value =
        serde_json::from_str(&h.ok("bob", &["stats", "lobby", "--json"])).unwrap();
    assert_eq!(v["room"], "lobby", "{v}");
    assert_eq!(v["messages"], 1, "{v}");
    assert_eq!(v["asks"]["created"], 1, "{v}");
    assert_eq!(v["claims_live"], 1, "{v}");
}

#[test]
fn a_member_of_another_room_is_refused_and_learns_nothing() {
    let h = Home::new();
    setup(&h);
    h.ok("carol", &["join", "elsewhere"]);
    let text = h.fail("carol", &["stats", "lobby"]);
    assert!(
        !text.contains("alice") && !text.contains("bob") && !text.contains("SECRET"),
        "{text}"
    );
    assert!(text.contains("members of a room"), "{text}");
}

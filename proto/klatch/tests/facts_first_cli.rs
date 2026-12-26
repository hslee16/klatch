//! #3057: the owner of a room may opt it into `--facts-first` briefings, which list the facts and the open decisions
//! apart from the other asks.
mod common;

use common::*;

fn briefing(h: &Home) -> String {
    h.ok(
        "newcomer",
        &[
            "hook",
            "--event",
            "SessionStart",
            "--board",
            "r",
            "--no-join",
        ],
    )
}

fn room() -> Home {
    let h = Home::new();
    h.ok("alice", &["join", "r"]);
    h.ok("bob", &["join", "r"]);
    h.ok("newcomer", &["join", "elsewhere"]);
    h.ok(
        "bob",
        &["fact", "r", "--how", "read the log", "the gate is slow"],
    );
    h.ok("bob", &["post", "r", "seeking: decision: ship or wait?"]);
    h.ok("bob", &["post", "r", "seeking: review: the parser"]);
    h
}

#[test]
fn a_room_that_did_not_opt_in_is_briefed_as_before() {
    let out = briefing(&room());
    assert!(out.contains("[briefing r]"), "{out}");
    assert!(
        !out.contains("facts:") && !out.contains("open decisions:"),
        "{out}"
    );
}

#[test]
fn an_opted_in_room_shows_facts_and_open_decisions_apart() {
    let h = room();
    let on = h.ok("alice", &["facts-first", "r", "on"]);
    assert!(on.contains("facts first"), "{on}");
    let out = briefing(&h);
    let at = |s: &str| {
        out.find(s)
            .unwrap_or_else(|| panic!("{s:?} missing: {out}"))
    };
    assert!(
        out.contains("the gate is slow") && out.contains("read the log"),
        "{out}"
    );
    assert!(at("facts: 1") < at("open decisions: 1"), "{out}");
    assert!(at("open decisions: 1") < at("open asks: 1"), "{out}");
    assert!(at("ship or wait?") < at("open asks: 1"), "{out}");
    assert!(at("the parser") > at("open asks: 1"), "{out}");

    h.ok("alice", &["facts-first", "r", "off"]);
    assert!(!briefing(&h).contains("facts:"));
}

#[test]
fn only_the_owner_sets_it_and_only_on_or_off() {
    let h = room();
    let o = h.run("bob", &["facts-first", "r", "on"]);
    let err = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(!o.status.success() && err.contains("room-owner"), "{err}");
    assert!(
        !h.run("alice", &["facts-first", "r", "maybe"])
            .status
            .success()
    );
}

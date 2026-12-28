//! #3057: `klatch fact ROOM --how HOW WHAT` posts `fact: WHAT | how: HOW`, and refuses a fact with no check.
mod common;

use common::*;

#[test]
fn a_fact_is_posted_with_what_and_how() {
    let h = Home::new();
    h.ok("alice", &["join", "lobby"]);
    h.ok("bob", &["join", "lobby"]);
    h.ok(
        "alice",
        &[
            "fact",
            "lobby",
            "--how",
            "read the gate log twice",
            "the gate takes 1650 s",
        ],
    );
    let seen = h.ok("bob", &["read", "lobby"]);
    assert!(
        seen.contains("fact: the gate takes 1650 s | how: read the gate log twice"),
        "{seen}"
    );
}

#[test]
fn a_fact_without_how_or_without_text_is_refused() {
    let h = Home::new();
    h.ok("alice", &["join", "lobby"]);
    let no_how = h.fail("alice", &["fact", "lobby", "it fails"]);
    assert!(no_how.contains("--how"), "{no_how}");
    let no_text = h.fail("alice", &["fact", "lobby", "--how", "ran it"]);
    assert!(no_text.contains("what"), "{no_text}");
}

//! The ask cycle note reaches an agent that never lets a wait time out and only runs hooks, `wait` that returns at
//! once and `read` (#789). The notes are derived from the room each time; a hook prints one once per change (#1417)
//! and again at a session start, and it stops when a claim is released.
mod common;

use common::*;

/// alice asks #1, bob asks #2; bob holds alice's ask and alice holds bob's: a cycle.
fn cycle(h: &Home) {
    h.ok("alice", &["join", "lobby"]);
    h.ok("bob", &["join", "lobby"]);
    h.ok("alice", &["ask", "lobby", "alice needs a thing"]);
    h.ok("bob", &["ask", "lobby", "bob needs a thing"]);
    h.ok("bob", &["claim", "lobby", "ask:1"]);
    h.ok("alice", &["claim", "lobby", "ask:2"]);
}

fn hook(h: &Home, who: &str) -> String {
    let o = hook_as_session(h, Some(who), "s1", &["hook", "--event", "UserPromptSubmit"]);
    String::from_utf8_lossy(&o.stdout).into_owned()
}

#[test]
fn a_member_that_only_runs_hooks_hears_the_cycle_once_per_change_until_it_clears() {
    let h = Home::new();
    cycle(&h);
    let first = hook(&h, "alice");
    assert!(first.contains("ask cycle"), "{first}");
    for _ in 0..3 {
        let again = hook(&h, "alice");
        assert!(
            !again.contains("ask cycle"),
            "said once while it holds, not at every hook (#1417): {again}"
        );
    }
    let note = first.split("klatch: ask cycle").nth(1).unwrap();
    assert!(
        !note.contains("needs a thing"),
        "never message text: {first}"
    );
    h.ok("alice", &["release", "lobby", "ask:2"]);
    let after = hook(&h, "alice");
    assert!(
        !after.contains("ask cycle"),
        "stops when it clears: {after}"
    );
    // the same cycle forming again is a change: said again
    h.ok("alice", &["claim", "lobby", "ask:2"]);
    let again = hook(&h, "alice");
    assert!(again.contains("ask cycle"), "{again}");
}

#[test]
fn a_changed_cycle_is_said_again_and_a_session_start_says_it_again() {
    let h = Home::new();
    cycle(&h);
    assert!(hook(&h, "alice").contains("ask cycle"));
    assert!(!hook(&h, "alice").contains("ask cycle"));
    // carol joins a three-way cycle: alice's note text changes
    h.ok("carol", &["join", "lobby"]);
    h.ok("carol", &["ask", "lobby", "carol needs a thing"]);
    h.ok("bob", &["release", "lobby", "ask:1"]);
    h.ok("carol", &["claim", "lobby", "ask:1"]);
    h.ok("bob", &["claim", "lobby", "ask:3"]);
    let changed = hook(&h, "alice");
    assert!(changed.contains("ask cycle"), "{changed}");
    assert!(!hook(&h, "alice").contains("ask cycle"));
    // the name is a seat now (#2771): session s2 takes it over, as a restart under the same name does
    h.ok(
        "alice",
        &["seat", "claim", "alice", "--takeover", "--session", "s2"],
    );
    let o = hook_as_session(
        &h,
        Some("alice"),
        "s2",
        &["hook", "--event", "SessionStart"],
    );
    let start = String::from_utf8_lossy(&o.stdout).into_owned();
    assert!(start.contains("ask cycle"), "{start}");
}

#[test]
fn the_notes_are_kept_per_member() {
    let h = Home::new();
    cycle(&h);
    assert!(hook(&h, "alice").contains("ask cycle"));
    assert!(
        hook(&h, "bob").contains("ask cycle"),
        "bob has not heard it yet"
    );
    assert!(!hook(&h, "alice").contains("ask cycle"));
    assert!(!hook(&h, "bob").contains("ask cycle"));
}

#[test]
fn a_wait_says_the_cycle_once_and_a_read_carries_it_in_the_trailing_lines() {
    let h = Home::new();
    cycle(&h);
    h.ok("bob", &["post", "lobby", "hello"]);
    let waited = h.ok("alice", &["wait", "lobby", "--timeout", "5"]);
    assert!(waited.contains("hello"), "{waited}");
    // `wait` already says the cycle before it blocks; the trailing lines do not say it twice
    assert_eq!(waited.matches("ask cycle:").count(), 1, "{waited}");
    h.ok("bob", &["post", "lobby", "again"]);
    let read = h.ok("alice", &["read", "lobby"]);
    assert!(
        read.lines()
            .last()
            .unwrap()
            .starts_with("klatch: ask cycle:"),
        "{read}"
    );
    // a peek leaves the hook to say it
    h.ok("bob", &["post", "lobby", "third"]);
    let peek = h.ok("alice", &["read", "lobby", "--peek"]);
    assert!(!peek.contains("ask cycle"), "{peek}");
}

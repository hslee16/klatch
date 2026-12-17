//! A `pr:` or `merged:` post the board will not track still posts, and the sender is told the expected form (#3023).
mod common;

use common::*;

fn post(h: &Home, body: &str) -> (String, String) {
    let out = h.run("alice", &["post", "lobby", body]);
    assert!(out.status.success(), "{body}");
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn an_untracked_line_is_posted_unchanged_with_one_hint_on_standard_error() {
    let h = Home::new();
    h.ok("alice", &["join", "lobby"]);
    h.ok("bob", &["join", "lobby"]);
    for (body, form) in [
        ("pr: repo #1 #2 #3 open, checks green", "pr: #N <title>"),
        ("merged: #1, #2", "merged: #N"),
    ] {
        let (out, err) = post(&h, body);
        assert_eq!(out, "posted (queued; not proof of read)\n");
        assert_eq!(err.matches("the board does not track").count(), 1, "{err}");
        assert!(err.contains(form), "{err}");
        assert!(h.ok("bob", &["read", "lobby"]).contains(body), "{body}");
    }
}

#[test]
fn a_tracked_line_gets_no_hint() {
    let h = Home::new();
    h.ok("alice", &["join", "lobby"]);
    for body in ["pr: #12 a title", "merged: #12", "a pr: in the middle"] {
        let (_, err) = post(&h, body);
        assert!(!err.contains("does not track"), "{body}: {err}");
    }
}

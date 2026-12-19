//! End-to-end tests: run the real binary against a throwaway KLATCH_HOME.
mod common;

use common::*;

#[test]
fn hook_with_event_prints_json_additional_context() {
    let h = Home::new();
    h.ok("alice", &["join", "r"]);
    h.ok("bob", &["post", "r", "ping \"quoted\""]);
    let out = h.ok("alice", &["hook", "--event", "PostToolUse"]);
    let v: serde_json::Value = serde_json::from_str(out.trim()).expect("one JSON object");
    assert_eq!(v["hookSpecificOutput"]["hookEventName"], "PostToolUse");
    let ctx = v["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert!(
        ctx.contains("from bob (unverified): ping \"quoted\""),
        "got: {ctx}"
    );
}

#[test]
fn a_message_the_hook_showed_is_still_readable_once() {
    let h = Home::new();
    h.ok("alice", &["join", "r"]);
    h.ok("bob", &["post", "r", "the ask"]);
    assert!(
        h.ok("alice", &["hook"])
            .contains("from bob (unverified): the ask")
    );
    assert!(h.ok("alice", &["read", "r"]).contains("the ask"));
    assert!(!h.ok("alice", &["read", "r"]).contains("the ask"));
}

#[test]
fn the_session_start_hook_briefs_on_the_open_asks_but_other_events_do_not() {
    let h = Home::new();
    h.ok("alice", &["join", "lobby"]);
    h.ok("alice", &["post", "lobby", "seeking: the api"]);
    h.ok("helper", &["join", "lobby"]);
    h.ok("helper", &["read", "lobby"]);
    let other = h.ok("helper", &["hook", "--event", "UserPromptSubmit"]);
    assert!(
        !other.contains("open ask"),
        "backlog outside session start: {other}"
    );
    let start = h.ok("helper", &["hook", "--event", "SessionStart"]);
    // the briefing lists the open asks (#1409), oldest first, instead of one digest line each
    assert!(start.contains("open asks: 1"), "got: {start}");
    assert!(start.contains("#1 ask alice"), "got: {start}");
}

// `--format context` (#3116): the shape a harness reads when it takes only `{"context": text}` from a hook (Hermes
// `pre_llm_call`). The digest is the same text, the object has that one key, and nothing is printed when there is no mail.

#[test]
fn format_context_prints_one_object_with_only_a_context_key() {
    let h = Home::new();
    h.ok("alice", &["join", "r"]);
    h.ok("bob", &["post", "r", "ping \"quoted\"\nsecond line"]);
    let out = h.ok("alice", &["hook", "--no-join", "--format", "context"]);
    let v: serde_json::Value = serde_json::from_str(out.trim()).expect("one JSON object");
    let keys: Vec<&String> = v.as_object().unwrap().keys().collect();
    assert_eq!(keys, vec!["context"], "got: {out}");
    let ctx = v["context"].as_str().unwrap();
    assert!(
        ctx.contains("from bob (unverified): ping \"quoted\""),
        "got: {ctx}"
    );
}

#[test]
fn format_context_prints_nothing_without_mail_and_shows_each_message_once() {
    let h = Home::new();
    h.ok("alice", &["join", "r"]);
    assert_eq!(
        h.ok("alice", &["hook", "--no-join", "--format", "context"]),
        ""
    );
    h.ok("bob", &["post", "r", "the ask"]);
    let first = h.ok("alice", &["hook", "--no-join", "--format", "context"]);
    assert!(first.contains("the ask"), "got: {first}");
    assert_eq!(
        h.ok("alice", &["hook", "--no-join", "--format", "context"]),
        "",
        "a message shown once is not shown again"
    );
}

#[test]
fn format_context_wins_over_an_event_shape_and_other_formats_are_unchanged() {
    let h = Home::new();
    h.ok("alice", &["join", "r"]);
    h.ok("bob", &["post", "r", "one"]);
    let out = h.ok(
        "alice",
        &[
            "hook",
            "--no-join",
            "--format",
            "context",
            "--event",
            "UserPromptSubmit",
        ],
    );
    let v: serde_json::Value = serde_json::from_str(out.trim()).unwrap();
    assert!(v.get("hookSpecificOutput").is_none(), "got: {out}");
    assert!(v["context"].as_str().unwrap().contains("one"));
    // the named formats print what they always printed
    h.ok("bob", &["post", "r", "two"]);
    let plain = h.ok("alice", &["hook", "--no-join", "--format", "plain"]);
    assert!(plain.contains("from bob (unverified): two"), "got: {plain}");
    assert!(serde_json::from_str::<serde_json::Value>(plain.trim()).is_err());
    h.ok("bob", &["post", "r", "three"]);
    let claude = h.ok(
        "alice",
        &[
            "hook",
            "--no-join",
            "--format",
            "claude",
            "--event",
            "UserPromptSubmit",
        ],
    );
    let v: serde_json::Value = serde_json::from_str(claude.trim()).unwrap();
    assert_eq!(v["hookSpecificOutput"]["hookEventName"], "UserPromptSubmit");
}

#[test]
fn an_unknown_format_is_refused() {
    let h = Home::new();
    h.ok("alice", &["join", "r"]);
    let out = h.run("alice", &["hook", "--no-join", "--format", "xml"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("context"));
}

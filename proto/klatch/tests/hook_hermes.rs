//! The claim hook against Hermes Agent's shell-hook input (#3049): `pre_tool_call` names its edit tools
//! `write_file` and `patch`, and `on_session_end` fires after every turn, so it maps to `Stop`, not `SessionEnd`.
//! The payload shape is the one in Hermes v1.0.7 `agent/shell_hooks.py`; no Hermes and no model is run.
mod common;

use common::*;
use std::process::Output;

fn claimed_by_bob() -> Home {
    let h = Home::new();
    h.ok("alice", &["join", "lobby"]);
    h.ok("bob", &["join", "lobby"]);
    h.ok("bob", &["claim", "lobby", "/w/src/a.rs"]);
    h
}

fn pre_tool_call(h: &Home, tool: &str, input: serde_json::Value) -> Output {
    let payload = serde_json::json!({
        "hook_event_name": "pre_tool_call", "tool_name": tool, "tool_input": input,
        "session_id": "20261226_000000_abc123", "cwd": "/w", "profile": "default", "extra": {}
    });
    h.run_stdin(
        "alice",
        &["hook", "--event", "PreToolUse"],
        &payload.to_string(),
    )
}

fn assert_blocked(o: &Output) {
    let err = String::from_utf8_lossy(&o.stderr);
    // exit 2 blocks a `pre_tool_call` in Hermes, with standard error as the reason
    assert_eq!(o.status.code(), Some(2), "{err}");
    assert!(err.contains("bob") && err.contains("a.rs"), "{err}");
}

#[test]
fn write_file_and_both_patch_shapes_on_a_claimed_path_are_blocked() {
    let h = claimed_by_bob();
    for (tool, input) in [
        (
            "write_file",
            serde_json::json!({"path": "src/a.rs", "content": "x"}),
        ),
        (
            "patch",
            serde_json::json!({"path": "/w/src/a.rs", "old_string": "a", "new_string": "b"}),
        ),
        (
            "patch",
            serde_json::json!({"mode": "patch",
                "patch": "*** Begin Patch\n*** Update File: src/a.rs\n@@\n-a\n+b\n*** End Patch"}),
        ),
    ] {
        assert_blocked(&pre_tool_call(&h, tool, input));
    }
}

#[test]
fn an_unclaimed_path_and_a_read_are_allowed() {
    let h = claimed_by_bob();
    for (tool, input) in [
        (
            "write_file",
            serde_json::json!({"path": "src/other.rs", "content": "x"}),
        ),
        ("read_file", serde_json::json!({"path": "src/a.rs"})),
    ] {
        let o = pre_tool_call(&h, tool, input);
        assert!(o.status.success(), "{tool}: {o:?}");
        assert!(out(&o).trim().is_empty(), "{tool}: {}", out(&o));
    }
}

#[test]
fn the_stop_event_keeps_claims_across_turns_and_session_end_frees_them() {
    let h = claimed_by_bob();
    let payload = r#"{"hook_event_name":"on_session_end","session_id":"s","cwd":"/w","extra":{"completed":true}}"#;
    for _ in 0..2 {
        let o = h.run_stdin("bob", &["hook", "--event", "Stop"], payload);
        assert!(o.status.success(), "{o:?}");
        assert!(h.ok("bob", &["claims", "lobby", "--mine"]).contains("a.rs"));
    }
    let o = h.run_stdin("bob", &["hook", "--event", "SessionEnd"], payload);
    assert!(o.status.success(), "{o:?}");
    assert!(!h.ok("alice", &["claims", "lobby"]).contains("a.rs"));
}

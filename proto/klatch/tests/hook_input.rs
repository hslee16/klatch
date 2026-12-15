//! A hook whose input is over 1 MiB, late or not JSON says so and never guesses who it is (#2384). Standard input that
//! is simply empty stays what it was: no input, no line.
mod common;

use common::*;
use std::io::Write;
use std::process::{Command, Output, Stdio};

const PRE: [&str; 3] = ["hook", "--event", "PreToolUse"];
const POST: [&str; 3] = ["hook", "--event", "PostToolUse"];

/// A tool call whose content alone is over 1 MiB; the top-level ids come first, as Claude Code writes them.
fn oversized(sid: &str, agent: Option<&str>) -> String {
    let agent = agent.map_or(String::new(), |a| format!(r#""agent_id":"{a}","#));
    let big = "x".repeat((1 << 20) + 10);
    format!(
        r#"{{"session_id":"{sid}",{agent}"cwd":"/w","tool_name":"Write","tool_input":{{"file_path":"/w/src/a.rs","content":"{big}"}}}}"#
    )
}

/// Run a hook with `payload` on standard input. With `hold`, standard input stays open until the hook has exited,
/// so the input is late. A hook that stops reading early closes the pipe, so a failed write is not an error.
fn feed(h: &Home, name: Option<&str>, payload: &str, hold: bool, args: &[&str]) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_klatch"));
    c.env_remove("KLATCH_IDENTITY_FILE")
        .env_clear()
        .env("KLATCH_HOME", &h.0)
        .env("KLATCH_KEY_DIR", h.0.join("keys"))
        .env("HOME", &h.0)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(n) = name {
        c.env("KLATCH_NAME", n);
    }
    let mut child = c.spawn().unwrap();
    let mut pipe = child.stdin.take().unwrap();
    let _ = pipe.write_all(payload.as_bytes());
    let open = hold.then_some(pipe);
    let o = child.wait_with_output().unwrap();
    drop(open);
    o
}

fn said(o: &Output) -> String {
    assert!(
        o.status.success(),
        "a hook never fails or blocks: {:?} {}",
        o.status,
        String::from_utf8_lossy(&o.stderr)
    );
    let text = out(o);
    if text.trim().is_empty() {
        return String::new();
    }
    let v: serde_json::Value = serde_json::from_str(text.trim()).expect("one JSON object");
    format!(
        "{}\n{}",
        v["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap_or_default(),
        v["systemMessage"].as_str().unwrap_or_default()
    )
}

fn claimed_by_bob() -> Home {
    let h = Home::new();
    h.ok("alice", &["join", "lobby"]);
    h.ok("bob", &["join", "lobby"]);
    h.ok("bob", &["claim", "lobby", "/w/src/a.rs"]);
    h
}

#[test]
fn an_oversized_tool_call_is_allowed_and_said_to_be_unchecked() {
    let h = claimed_by_bob();
    let line = said(&feed(
        &h,
        Some("alice"),
        &oversized("s-1", None),
        false,
        &PRE,
    ));
    assert!(line.contains("could not check claims"), "{line}");
    assert!(line.contains("over 1 MiB"), "{line}");
    assert!(line.contains("not checked"), "{line}");
    assert!(!line.contains("xxxx"), "no input text is echoed: {line}");
}

#[test]
fn the_opt_in_pre_edit_warning_says_so_too() {
    let h = claimed_by_bob();
    let args = ["hook", "--event", "PreToolUse", "--pre-edit-warn"];
    let line = said(&feed(
        &h,
        Some("alice"),
        &oversized("s-1", None),
        false,
        &args,
    ));
    assert!(line.contains("over 1 MiB"), "{line}");
}

#[test]
fn a_late_tool_call_is_allowed_and_said_to_be_unchecked() {
    let h = claimed_by_bob();
    let line = said(&feed(
        &h,
        Some("alice"),
        r#"{"session_id":"s-1","#,
        true,
        &PRE,
    ));
    assert!(line.contains("did not arrive"), "{line}");
    assert!(line.contains("not checked"), "{line}");
}

#[test]
fn input_that_is_not_json_is_said_to_be_unreadable() {
    let h = claimed_by_bob();
    let line = said(&feed(&h, Some("alice"), "{\"session_id\":", false, &PRE));
    assert!(line.contains("not valid JSON"), "{line}");
}

#[test]
fn empty_input_is_no_input_and_prints_no_line() {
    let h = claimed_by_bob();
    for payload in ["", "\n"] {
        assert_eq!(said(&feed(&h, Some("alice"), payload, false, &PRE)), "");
    }
}

#[test]
fn an_oversized_post_tool_use_says_so_beside_the_mail_it_delivers() {
    let h = Home::new();
    h.ok("alice", &["join", "lobby"]);
    h.ok("bob", &["post", "lobby", "for alice"]);
    let line = said(&feed(
        &h,
        Some("alice"),
        &oversized("s-1", None),
        false,
        &POST,
    ));
    assert!(line.contains("could not read the hook input"), "{line}");
    assert!(line.contains("for alice"), "{line}");
}

#[test]
fn an_oversized_hook_of_a_subagent_still_leaves_the_parents_mail_unread() {
    let h = Home::new();
    h.ok("parent", &["join", "lobby"]);
    h.ok("bob", &["post", "lobby", "for the parent"]);
    let sub = oversized("s-1", Some("agent-1"));
    assert_eq!(said(&feed(&h, Some("parent"), &sub, false, &POST)), "");
    assert!(
        h.ok("parent", &["read", "lobby"])
            .contains("for the parent")
    );
}

#[test]
fn an_oversized_stop_tells_the_human_and_adds_nothing_to_the_context() {
    let h = Home::new();
    h.ok("alice", &["join", "lobby"]);
    let args = ["hook", "--event", "Stop"];
    let o = feed(&h, Some("alice"), &oversized("s-1", None), false, &args);
    assert!(o.status.success());
    let v: serde_json::Value = serde_json::from_str(out(&o).trim()).unwrap();
    assert!(v["systemMessage"].as_str().unwrap().contains("over 1 MiB"));
    assert!(v.get("hookSpecificOutput").is_none(), "{v}");
}

#[test]
fn the_session_id_of_an_oversized_input_names_the_remembered_member() {
    let h = Home::new();
    h.ok("alice", &["join", "lobby"]);
    let start = ["hook", "--event", "SessionStart"];
    assert!(
        hook_as_session(&h, Some("alice"), "sess-big", &start)
            .status
            .success()
    );
    let args = ["--discover", "hook", "--event", "SessionEnd"];
    let end = feed(&h, None, &oversized("sess-big", None), false, &args);
    assert!(end.status.success());
    assert!(end.stdout.is_empty(), "SessionEnd prints nothing");
    let who = h.ok("bob", &["who", "lobby", "--all"]);
    let line = who.lines().find(|l| l.starts_with("alice")).unwrap();
    assert!(line.contains("status: done"), "{who}");
}

#[test]
fn a_hook_that_cannot_tell_who_it_is_says_why_and_acts_as_nobody() {
    let h = Home::new().with_store();
    let args = ["--discover", "hook", "--event", "UserPromptSubmit"];
    let line = said(&feed(&h, None, "{\"cut", false, &args));
    assert!(line.contains("not valid JSON"), "{line}");
    let pre = ["--discover", "hook", "--event", "PreToolUse"];
    let line = said(&feed(&h, None, "{\"cut", false, &pre));
    assert!(line.contains("not checked"), "{line}");
    assert!(line.contains("not valid JSON"), "{line}");
}

#[test]
fn a_codex_hook_with_unreadable_input_does_not_take_the_inherited_thread_id() {
    let h = Home::new().with_store();
    let mut c = Command::new(env!("CARGO_BIN_EXE_klatch"));
    c.env_remove("KLATCH_IDENTITY_FILE")
        .env_clear()
        .env("KLATCH_HOME", &h.0)
        .env("KLATCH_KEY_DIR", h.0.join("keys"))
        .env("HOME", &h.0)
        .env("CODEX_THREAD_ID", "outer-thread")
        .args(["--codex", "hook", "--event", "UserPromptSubmit"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = c.spawn().unwrap();
    child.stdin.take().unwrap().write_all(b"{\"cut").unwrap();
    let line = said(&child.wait_with_output().unwrap());
    assert!(line.contains("not valid JSON"), "{line}");
}

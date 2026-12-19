//! #3096: `klatch session start|prompt|end` is the harness-neutral front for the hook logic: the same acts, printed as
//! plain text, with no harness JSON on either side.
mod common;

use common::*;

fn text(o: &std::process::Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

#[test]
fn session_end_frees_the_callers_claims_and_prints_nothing() {
    let h = Home::new();
    h.ok("a", &["join", "lobby"]);
    h.ok("b", &["join", "lobby"]);
    h.ok("a", &["claim", "lobby", "src/a.rs"]);
    h.ok("b", &["claim", "lobby", "src/b.rs"]);
    let o = h.run("a", &["session", "end"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(text(&o).is_empty(), "the session is over: {}", text(&o));
    let left = h.ok("b", &["claims", "lobby"]);
    assert!(!left.contains("src/a.rs"), "a's claim is freed: {left}");
    assert!(left.contains("src/b.rs"), "b's claim stays: {left}");
}

#[test]
fn session_prompt_prints_the_digest_as_plain_text() {
    let h = Home::new();
    h.ok("a", &["join", "lobby"]);
    h.ok("b", &["post", "lobby", "news-from-b"]);
    let o = h.run("a", &["session", "prompt"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let out = text(&o);
    assert!(out.contains("news-from-b"), "{out}");
    assert!(
        !out.trim_start().starts_with('{'),
        "plain text, not harness JSON: {out}"
    );
}

#[test]
fn session_prompt_json_is_one_object_with_the_context() {
    let h = Home::new();
    h.ok("a", &["join", "lobby"]);
    h.ok("b", &["post", "lobby", "news-from-b"]);
    let o = h.run("a", &["session", "prompt", "--json"]);
    let v: serde_json::Value = serde_json::from_str(text(&o).trim()).unwrap();
    assert!(
        v["context"].as_str().unwrap().contains("news-from-b"),
        "{v}"
    );
}

#[test]
fn session_start_prints_the_board_and_convention_as_plain_text() {
    let h = Home::new().with_store();
    let o = h.run("a", &["session", "start"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let out = text(&o);
    assert!(out.contains("ticket:602"), "the convention text: {out}");
    assert!(!out.trim_start().starts_with('{'), "plain text: {out}");
}

#[test]
fn an_unknown_event_is_refused() {
    let h = Home::new();
    let o = h.run("a", &["session", "bogus"]);
    assert!(!o.status.success());
}

//! Numbered seats (#3453, #3492): interactive and Agent SDK sessions that start under one name get `name`, `name-2`,
//! ... and each keeps its own; every other session behaves as before.
mod common;

use common::*;
use std::io::Write;
use std::process::{Output, Stdio};

/// The harness registry's record of `session`, filed as `<pid>.json` under the fake home.
fn record(h: &Home, pid: u32, session: &str, entrypoint: &str) {
    let dir = h.0.join(".claude/sessions");
    std::fs::create_dir_all(&dir).unwrap();
    let text = format!(
        r#"{{"pid":{pid},"sessionId":"{session}","cwd":"/w","procStart":"1","pidDomain":"none","kind":"interactive","entrypoint":"{entrypoint}"}}"#
    );
    std::fs::write(dir.join(format!("{pid}.json")), text).unwrap();
}

fn hook(h: &Home, name: &str, sid: &str, event: &str, source: &str) -> Output {
    let input =
        format!(r#"{{"session_id":"{sid}","hook_event_name":"{event}","source":"{source}"}}"#);
    let mut c = h.command_at(name, &["hook", "--event", event], &h.0, &h.0);
    let mut child = c
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

fn start(h: &Home, sid: &str) -> Output {
    hook(h, "front", sid, "SessionStart", "startup")
}

/// A command the agent of `sid` runs: the typed name is still the base, the harness sets the session id.
fn post(h: &Home, sid: &str, text: &str) {
    let o = h
        .command_at("front", &["post", "lobby", text], &h.0, &h.0)
        .env("CLAUDE_CODE_SESSION_ID", sid)
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
}

fn author_of(h: &Home, text: &str) -> String {
    let history = h.ok("reader", &["history", "lobby"]);
    let line = history
        .lines()
        .find(|l| l.contains(text))
        .unwrap_or_else(|| panic!("{text} not in {history}"));
    // `[seq time author (evidence)] text`
    line.split_whitespace().nth(2).unwrap().to_string()
}

fn who(h: &Home) -> String {
    h.ok("reader", &["who", "lobby", "--all"])
}

#[test]
fn a_second_interactive_session_takes_the_next_number_and_keeps_it() {
    let h = Home::new().with_store();
    record(&h, 900_001, "sess-a", "cli");
    record(&h, 900_002, "sess-b", "cli");
    start(&h, "sess-a");
    start(&h, "sess-b");
    post(&h, "sess-a", "from the first");
    post(&h, "sess-b", "from the second");
    assert_eq!(author_of(&h, "from the first"), "front");
    assert_eq!(author_of(&h, "from the second"), "front-2");
    // a later hook of each neither displaces the other nor moves
    hook(&h, "front", "sess-a", "UserPromptSubmit", "");
    hook(&h, "front", "sess-b", "Stop", "");
    post(&h, "sess-a", "first again");
    post(&h, "sess-b", "second again");
    assert_eq!(author_of(&h, "first again"), "front");
    assert_eq!(author_of(&h, "second again"), "front-2");
}

#[test]
fn a_resumed_session_takes_its_own_back_and_a_new_one_the_lowest_free() {
    let h = Home::new().with_store();
    for (pid, sid) in [
        (900_001, "sess-a"),
        (900_002, "sess-b"),
        (900_003, "sess-c"),
    ] {
        record(&h, pid, sid, "cli");
    }
    start(&h, "sess-a");
    start(&h, "sess-b");
    hook(&h, "front", "sess-a", "SessionEnd", "");
    hook(&h, "front", "sess-b", "SessionEnd", "");
    hook(&h, "front", "sess-b", "SessionStart", "resume");
    post(&h, "sess-b", "back again");
    assert_eq!(author_of(&h, "back again"), "front-2");
    start(&h, "sess-c");
    post(&h, "sess-c", "a new one");
    assert_eq!(author_of(&h, "a new one"), "front");
}

#[test]
fn a_claude_p_session_is_not_numbered() {
    let h = Home::new().with_store();
    record(&h, 900_001, "sess-a", "cli");
    record(&h, 900_002, "sess-headless", "sdk-cli");
    start(&h, "sess-a");
    start(&h, "sess-headless");
    let who = who(&h);
    assert_lacks(&who, &["front-2"]);
}

#[test]
fn a_desktop_app_session_is_numbered_like_a_terminal_one() {
    let h = Home::new().with_store();
    record(&h, 900_001, "sess-a", "cli");
    record(&h, 900_002, "sess-desk", "claude-desktop");
    start(&h, "sess-a");
    start(&h, "sess-desk");
    post(&h, "sess-desk", "from the desktop");
    assert_eq!(author_of(&h, "from the desktop"), "front-2");
}

#[test]
fn an_agent_the_desktop_app_runs_by_itself_is_not_numbered() {
    let h = Home::new().with_store();
    record(&h, 900_001, "sess-a", "cli");
    record(&h, 900_002, "sess-local", "local-agent");
    start(&h, "sess-a");
    start(&h, "sess-local");
    assert_lacks(&who(&h), &["front-2"]);
}

#[test]
fn a_session_of_an_app_built_on_the_sdk_is_numbered() {
    for entrypoint in ["sdk-ts", "sdk-py"] {
        let h = Home::new().with_store();
        record(&h, 900_001, "sess-a", "cli");
        record(&h, 900_002, "sess-sdk", entrypoint);
        start(&h, "sess-a");
        start(&h, "sess-sdk");
        post(&h, "sess-sdk", "from the sdk");
        assert_eq!(author_of(&h, "from the sdk"), "front-2", "{entrypoint}");
    }
}

/// A set name is the base: with nobody else on it, it is used as it is, and another one typed on a command wins
/// over the number the session holds.
#[test]
fn a_set_name_wins_over_the_number_a_session_holds() {
    let h = Home::new().with_store();
    record(&h, 900_001, "sess-a", "sdk-ts");
    record(&h, 900_002, "sess-b", "sdk-ts");
    start(&h, "sess-a");
    post(&h, "sess-a", "alone");
    assert_eq!(author_of(&h, "alone"), "front");
    start(&h, "sess-b");
    let o = h
        .command_at("helper", &["post", "lobby", "typed"], &h.0, &h.0)
        .env("CLAUDE_CODE_SESSION_ID", "sess-b")
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(author_of(&h, "typed"), "helper");
}

#[test]
fn a_session_with_no_registry_record_is_not_numbered() {
    let h = Home::new().with_store();
    record(&h, 900_001, "sess-a", "cli");
    start(&h, "sess-a");
    start(&h, "sess-unknown");
    assert_lacks(&who(&h), &["front-2"]);
}

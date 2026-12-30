//! `D<N>: words` at the start of a prompt is recorded as the user's decision by the `UserPromptSubmit` hook (#3253).
mod common;

use common::*;
use std::io::Write;
use std::process::{Command, Stdio};

/// Run the prompt hook for `name` with `prompt`, in a session started by `entry`.
fn prompt(h: &Home, name: &str, prompt: &str, entry: &str, agent: Option<&str>) -> String {
    let mut input = serde_json::json!({"session_id": "s-1", "cwd": "/w", "prompt": prompt});
    if let Some(a) = agent {
        input["agent_id"] = a.into();
    }
    let mut child = Command::new(env!("CARGO_BIN_EXE_klatch"))
        .env_remove("KLATCH_IDENTITY_FILE")
        .env_clear()
        .env("KLATCH_HOME", &h.0)
        .env("KLATCH_KEY_DIR", h.0.join("keys"))
        .env("HOME", &h.0)
        .env("KLATCH_NAME", name)
        .env("CLAUDE_CODE_ENTRYPOINT", entry)
        .args(["hook", "--event", "UserPromptSubmit"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.to_string().as_bytes())
        .unwrap();
    let o = child.wait_with_output().unwrap();
    assert!(o.status.success());
    out(&o)
}

fn room_with_a_decision_ask() -> (Home, String) {
    let h = Home::new();
    h.ok("alice", &["join", "lobby"]);
    h.ok("bob", &["join", "lobby"]);
    h.ok("bob", &["ask", "lobby", "decision: A or B?"]);
    let json = h.ok("bob", &["history", "lobby", "--json"]);
    let n = json
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .find(|v| {
            v["text"]
                .as_str()
                .is_some_and(|t| t.starts_with("seeking:"))
        })
        .unwrap()["seq"]
        .to_string();
    (h, n)
}

fn decisions(h: &Home) -> String {
    h.ok("bob", &["history", "lobby", "--decisions"])
}

#[test]
fn the_leading_line_is_recorded_and_the_rest_of_the_prompt_is_not() {
    let (h, n) = room_with_a_decision_ask();
    let said = prompt(
        &h,
        "alice",
        &format!("D{n}: B\nzebra-private-words"),
        "cli",
        None,
    );
    assert!(said.contains("recorded"), "{said}");
    let got = decisions(&h);
    assert!(got.contains(&format!("#{n}")) && got.contains('B'), "{got}");
    assert!(
        got.contains("alice") && got.contains("from a user prompt"),
        "{got}"
    );
    let all = h.ok("bob", &["history", "lobby"]);
    assert!(!all.contains("zebra-private-words"), "{all}");
}

#[test]
fn a_subagent_a_programmatic_session_and_a_posted_line_record_nothing() {
    let (h, n) = room_with_a_decision_ask();
    prompt(&h, "alice", &format!("D{n}: B"), "sdk-cli", None);
    prompt(&h, "alice", &format!("D{n}: B"), "cli", Some("a-1"));
    prompt(&h, "alice", &format!("see D{n}: B"), "cli", None);
    h.ok(
        "alice",
        &[
            "post",
            "lobby",
            &format!("answer to #{n}: B (from a user prompt)"),
        ],
    );
    let got = decisions(&h);
    assert!(got.contains("no decisions recorded"), "{got}");
}

/// The board's section for what waits on the user, or "" when it has none.
fn waiting(h: &Home) -> String {
    let board = h.ok("bob", &["board", "lobby"]);
    board
        .lines()
        .skip_while(|l| !l.starts_with("waiting on your user"))
        .enumerate()
        .take_while(|(i, l)| *i == 0 || l.starts_with(' '))
        .map(|(_, l)| format!("{l}\n"))
        .collect()
}

#[test]
fn the_board_shows_a_decision_as_waiting_until_the_user_answers_it() {
    let (h, n) = room_with_a_decision_ask();
    h.ok("bob", &["ask", "lobby", "review: not a decision"]);
    let before = waiting(&h);
    assert!(before.contains(&format!("#{n} bob")), "{before}");
    assert!(before.contains("A or B?"), "{before}");
    assert!(!before.contains("not a decision"), "{before}");
    // a member's words claiming the user said so are not the user's record
    h.ok(
        "alice",
        &["post", "lobby", &format!("my user decided #{n}: B")],
    );
    assert_eq!(waiting(&h).lines().count(), 2, "{}", waiting(&h));
    // the asker's own session records it: the ask stays open for klatch (an asker's answer ends none) and waits no more
    prompt(&h, "bob", &format!("D{n}: B"), "cli", None);
    assert_eq!(waiting(&h), "");
    assert!(
        h.ok("bob", &["asks", "lobby"]).contains("A or B?"),
        "the ask is still open"
    );
}

#[test]
fn a_claimers_answer_takes_a_decision_off_the_waiting_list_and_a_reopen_puts_it_back() {
    let (h, n) = room_with_a_decision_ask();
    h.ok("alice", &["answer", "lobby", &n.to_string(), "B"]);
    assert_eq!(waiting(&h), "");
    h.ok("bob", &["post", "lobby", &format!("reopen #{n}: why B?")]);
    assert!(
        waiting(&h).contains(&format!("#{n} bob")),
        "{}",
        waiting(&h)
    );
    h.ok("alice", &["answer", "lobby", &n.to_string(), "because"]);
    assert_eq!(waiting(&h), "");
}

#[test]
fn an_answer_by_a_member_that_never_claimed_the_decision_leaves_it_waiting() {
    let (h, n) = room_with_a_decision_ask();
    h.ok("alice", &["claim", "lobby", &format!("ask:{n}")]);
    h.ok("carol", &["join", "lobby"]);
    h.ok("carol", &["post", "lobby", &format!("answer to #{n}: B")]);
    assert!(
        waiting(&h).contains(&format!("#{n} bob")),
        "{}",
        waiting(&h)
    );
    h.ok("alice", &["post", "lobby", &format!("answer to #{n}: B")]);
    assert_eq!(waiting(&h), "");
}

#[test]
fn a_claim_need_info_partial_or_declined_leaves_a_decision_waiting() {
    let (h, n) = room_with_a_decision_ask();
    h.ok("alice", &["claim", "lobby", &format!("ask:{n}")]);
    for words in ["need-info", "partial", "declined"] {
        let body = match words {
            "declined" => format!("declined #{n}: busy"),
            w => format!("{w} #{n}: which one?"),
        };
        h.ok("alice", &["post", "lobby", &body]);
        assert_eq!(waiting(&h).lines().count(), 2, "{words}: {}", waiting(&h));
    }
}

#[test]
fn a_closed_decision_ask_no_longer_waits() {
    let (h, n) = room_with_a_decision_ask();
    h.ok(
        "bob",
        &["post", "lobby", &format!("closed #{n} unresolved")],
    );
    assert_eq!(waiting(&h), "");
}

//! #3066: `klatch stats --me` shows a member its own counters and nothing about anyone else or any message text.
mod common;

use common::*;

fn setup(h: &Home) {
    h.ok("alice", &["join", "lobby"]);
    h.ok("bob", &["join", "lobby"]);
    h.ok(
        "bob",
        &["ask", "lobby", "review: PR 12 SECRET-ASK-TEXT @alice"],
    );
    h.ok("alice", &["claim", "lobby", "src/a.rs"]);
}

#[test]
fn a_member_sees_what_it_owes_and_holds_and_no_text() {
    let h = Home::new();
    setup(&h);
    let out = h.ok("alice", &["stats", "--me"]);
    assert!(out.contains("owed 1"), "{out}");
    assert!(out.contains("claims held 1"), "{out}");
    assert!(!out.contains("SECRET") && !out.contains("bob"), "{out}");
}

#[test]
fn the_asker_sees_its_open_ask_as_opened_and_owes_nothing() {
    let h = Home::new();
    setup(&h);
    let v: serde_json::Value =
        serde_json::from_str(&h.ok("bob", &["stats", "--me", "--json"])).unwrap();
    assert_eq!(v["member"], "bob", "{v}");
    assert_eq!(v["rooms"][0]["owed"], 0, "{v}");
    assert_eq!(v["rooms"][0]["opened"], 1, "{v}");
}

#[test]
fn stats_without_a_room_or_me_says_what_to_run() {
    let h = Home::new();
    setup(&h);
    let text = h.fail("alice", &["stats"]);
    assert!(
        text.contains("stats --me") && text.contains("stats ROOM"),
        "{text}"
    );
}

// the room tier (#3058)

#[test]
fn a_member_reads_the_counts_of_its_room_and_no_text() {
    let h = Home::new();
    setup(&h);
    h.ok("alice", &["post", "lobby", "plain words SECRET-BODY-3058"]);
    let out = h.ok("bob", &["stats", "lobby"]);
    assert!(out.contains("room lobby"), "{out}");
    assert!(out.contains("messages: 2"), "{out}");
    assert!(out.contains("asks: 1 opened"), "{out}");
    assert!(!out.contains("SECRET"), "{out}");
}

#[test]
fn the_room_view_is_json_on_request() {
    let h = Home::new();
    setup(&h);
    let v: serde_json::Value =
        serde_json::from_str(&h.ok("bob", &["stats", "lobby", "--json"])).unwrap();
    assert_eq!(v["room"], "lobby", "{v}");
    assert_eq!(v["messages"], 1, "{v}");
    assert_eq!(v["asks"]["created"], 1, "{v}");
    assert_eq!(v["claims_live"], 1, "{v}");
}

#[test]
fn a_member_of_another_room_is_refused_and_learns_nothing() {
    let h = Home::new();
    setup(&h);
    h.ok("carol", &["join", "elsewhere"]);
    let text = h.fail("carol", &["stats", "lobby"]);
    assert!(
        !text.contains("alice") && !text.contains("bob") && !text.contains("SECRET"),
        "{text}"
    );
    assert!(text.contains("members of a room"), "{text}");
}

// the rest of the self view (#3066): posts, parts, this session's hook bytes, and the briefing line

fn mine(h: &Home, who: &str) -> serde_json::Value {
    serde_json::from_str(&h.ok(who, &["stats", "--me", "--json"])).unwrap()
}

fn start(h: &Home, who: &str, payload: &str) -> String {
    let o = hook_with_payload(h, Some(who), payload, &["hook", "--event", "SessionStart"]);
    assert!(o.status.success(), "{o:?}");
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn number_before(board: &str, needle: &str) -> String {
    let line = board
        .lines()
        .find(|l| l.contains(needle))
        .unwrap_or_else(|| panic!("no line with {needle}: {board}"));
    let at = line.find('#').expect("a number") + 1;
    line[at..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect()
}

#[test]
fn a_member_sees_how_many_posts_are_its_own() {
    let h = Home::new();
    setup(&h);
    h.ok("alice", &["post", "lobby", "one SECRET-BODY"]);
    h.ok("alice", &["post", "lobby", "two SECRET-BODY"]);
    assert_eq!(mine(&h, "alice")["rooms"][0]["posts"], 2);
    let out = h.ok("alice", &["stats", "--me"]);
    assert!(
        out.contains("posts 2") && !out.contains("SECRET") && !out.contains("bob"),
        "{out}"
    );
}

#[test]
fn a_member_sees_the_goal_parts_it_holds() {
    let h = Home::new();
    setup(&h);
    h.ok("bob", &["goal", "lobby", "ship SECRET-GOAL"]);
    let g = number_before(&h.ok("bob", &["board", "lobby"]), "SECRET-GOAL");
    h.ok("bob", &["part", "lobby", &g, "lex SECRET-PART"]);
    let p = number_before(&h.ok("bob", &["board", "lobby"]), "SECRET-PART");
    h.ok("alice", &["claim", "lobby", &format!("part:{p}")]);
    assert_eq!(mine(&h, "alice")["rooms"][0]["parts_held"], 1);
    assert_eq!(mine(&h, "bob")["rooms"][0]["parts_held"], 0);
    let out = h.ok("alice", &["stats", "--me"]);
    assert!(
        out.contains("parts held 1") && !out.contains("SECRET"),
        "{out}"
    );
}

#[test]
fn a_member_sees_what_its_hooks_printed_against_the_session_budget() {
    let h = Home::new();
    setup(&h);
    start(&h, "alice", r#"{"session_id":"s1"}"#);
    let v = mine(&h, "alice");
    assert!(v["hook_bytes"]["used"].as_i64().unwrap() > 0, "{v}");
    assert_eq!(v["hook_bytes"]["budget"], 48_000, "{v}");
    let out = h.ok("alice", &["stats", "--me"]);
    assert!(out.contains("of 48000"), "{out}");
}

#[test]
fn a_session_start_says_when_asks_wait_for_the_member_and_is_silent_otherwise() {
    let h = Home::new();
    setup(&h);
    let text = start(&h, "alice", r#"{"session_id":"s1","source":"compact"}"#);
    assert!(text.contains("1 ask to you unanswered, oldest "), "{text}");
    let asker = start(&h, "bob", r#"{"session_id":"s2","source":"compact"}"#);
    assert!(!asker.contains("to you unanswered"), "{asker}");
}

// time from hook timestamps (#3071)

fn hook_in(h: &Home, who: &str, args: &[&str], stdin: &str) {
    let o = h.run_stdin(who, args, stdin);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
}

fn run_hook(h: &Home, event: &str) {
    hook_in(h, "alice", &["hook", "--event", event], "{}");
}

#[test]
fn time_is_not_measured_without_a_stop_hook_and_is_not_shown_as_zero() {
    let h = Home::new();
    setup(&h);
    run_hook(&h, "PostToolUse");
    let out = h.ok("alice", &["stats", "--me"]);
    assert!(out.contains("time: not measured"), "{out}");
    let v: serde_json::Value =
        serde_json::from_str(&h.ok("alice", &["stats", "--me", "--json"])).unwrap();
    assert!(v["time"].is_null(), "{v}");
}

#[test]
fn turns_and_tool_calls_are_counted_from_the_hooks_and_no_tool_text_is_kept() {
    let h = Home::new();
    setup(&h);
    hook_in(
        &h,
        "alice",
        &["hook", "--event", "UserPromptSubmit"],
        r#"{"prompt":"SECRET-PROMPT-3071"}"#,
    );
    for _ in 0..2 {
        hook_in(
            &h,
            "alice",
            &["hook", "--event", "PostToolUse"],
            r#"{"tool_name":"Bash","tool_input":{"command":"SECRET-ARG-3071"}}"#,
        );
    }
    run_hook(&h, "Stop");
    let out = h.ok("alice", &["stats", "--me"]);
    assert!(out.contains("tool calls 2"), "{out}");
    assert!(out.contains("in turns"), "{out}");
    let v: serde_json::Value =
        serde_json::from_str(&h.ok("alice", &["stats", "--me", "--json"])).unwrap();
    assert_eq!(v["time"]["tool_calls"], 2, "{v}");
    assert!(v["time"]["in_turn_secs"].is_u64(), "{v}");
    assert!(v["time"]["between_turns_secs"].is_u64(), "{v}");
    assert!(
        !out.contains("SECRET") && !v.to_string().contains("SECRET"),
        "{out} {v}"
    );
}

#[test]
fn compactions_are_counted_from_a_session_start_that_says_so() {
    let h = Home::new();
    setup(&h);
    hook_in(&h, "alice", &["hook", "--event", "SessionStart"], "{}");
    run_hook(&h, "UserPromptSubmit");
    for _ in 0..2 {
        hook_in(
            &h,
            "alice",
            &["hook", "--event", "SessionStart"],
            r#"{"source":"compact"}"#,
        );
    }
    h.ok("alice", &["session", "compact"]);
    run_hook(&h, "UserPromptSubmit");
    run_hook(&h, "Stop");
    let out = h.ok("alice", &["stats", "--me"]);
    assert!(out.contains("compactions 3"), "{out}");
    let v: serde_json::Value =
        serde_json::from_str(&h.ok("alice", &["stats", "--me", "--json"])).unwrap();
    assert_eq!(v["time"]["compactions"], 3, "{v}");
}

// plain mentions and answers given (#3066)

#[test]
fn a_mention_with_no_reply_is_counted_until_the_member_posts() {
    let h = Home::new();
    setup(&h);
    // the ask of setup names alice too: asks are counted as owed, not as mentions
    assert_eq!(mine(&h, "alice")["rooms"][0]["mentions"], 0);
    h.ok("bob", &["post", "lobby", "@alice SECRET-MENTION one"]);
    h.ok("bob", &["post", "lobby", "@alice SECRET-MENTION two"]);
    let v = mine(&h, "alice");
    assert_eq!(v["rooms"][0]["mentions"], 2, "{v}");
    assert!(v["rooms"][0]["oldest_mention_seconds"].is_i64(), "{v}");
    let out = h.ok("alice", &["stats", "--me"]);
    assert!(out.contains("mentions unanswered 2 (oldest "), "{out}");
    assert!(!out.contains("SECRET") && !out.contains("bob"), "{out}");
    h.ok("alice", &["post", "lobby", "seen"]);
    let v = mine(&h, "alice");
    assert_eq!(v["rooms"][0]["mentions"], 0, "{v}");
    assert!(v["rooms"][0]["oldest_mention_seconds"].is_null(), "{v}");
}

#[test]
fn a_member_sees_how_many_answers_it_gave() {
    let h = Home::new();
    setup(&h);
    assert_eq!(mine(&h, "alice")["rooms"][0]["answers"], 0);
    let n = number_before(&h.ok("alice", &["board", "lobby"]), "SECRET-ASK-TEXT");
    h.ok("alice", &["answer", "lobby", &n, "SECRET-ANSWER"]);
    assert_eq!(mine(&h, "alice")["rooms"][0]["answers"], 1);
    assert_eq!(mine(&h, "bob")["rooms"][0]["answers"], 0);
    let out = h.ok("alice", &["stats", "--me"]);
    assert!(
        out.contains("answers 1") && !out.contains("SECRET"),
        "{out}"
    );
}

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
fn session_prompt_no_join_shows_the_digest_without_joining_the_lobby() {
    let h = Home::new();
    h.ok("b", &["join", "lobby"]);
    let o = h.run("a", &["session", "prompt", "--no-join"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let who = h.ok("b", &["who", "lobby"]);
    assert!(
        !who.lines()
            .any(|l| l.split_whitespace().next() == Some("a")),
        "{who}"
    );
}

#[test]
fn session_end_takes_the_checkpoint_consent() {
    let h = Home::new();
    h.ok("a", &["join", "lobby"]);
    h.ok("a", &["claim", "lobby", "src/a.rs"]);
    h.ok(
        "a",
        &[
            "session",
            "tool",
            "edit",
            "--path",
            "src/a.rs",
            "--checkpoint",
        ],
    );
    let o = h.run("a", &["session", "end", "--checkpoint"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    h.ok("b", &["join", "lobby"]);
    let tasks = h.ok("b", &["tasks", "lobby"]);
    assert!(tasks.contains("machine checkpoint"), "{tasks}");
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

fn status_of(h: &Home, member: &str) -> String {
    h.ok("watcher", &["who", "lobby"])
        .lines()
        .find(|l| l.starts_with(&format!("{member}\t")))
        .and_then(|l| {
            l.split('\t')
                .find_map(|p| p.strip_prefix("status: ").map(String::from))
        })
        .unwrap_or_default()
}

#[test]
fn session_tool_claims_an_edited_path_only_with_the_consent_and_only_for_an_edit_or_write() {
    let h = Home::new();
    h.ok("a", &["join", "lobby"]);
    // no consent flag: nothing is claimed
    h.ok("a", &["session", "tool", "edit", "--path", "src/none.rs"]);
    // a run or a read has no file worth claiming
    h.ok(
        "a",
        &[
            "session",
            "tool",
            "run",
            "--path",
            "src/run.rs",
            "--passive-claims",
        ],
    );
    h.ok(
        "a",
        &[
            "session",
            "tool",
            "edit",
            "--path",
            "src/a.rs",
            "--passive-claims",
        ],
    );
    let claims = h.ok("a", &["claims", "lobby", "--mine"]);
    assert!(claims.contains("src/a.rs"), "{claims}");
    assert!(
        !claims.contains("src/none.rs") && !claims.contains("src/run.rs"),
        "{claims}"
    );
}

#[test]
fn session_tool_tells_when_another_member_holds_the_path_and_never_blocks() {
    let h = Home::new();
    h.ok("a", &["join", "lobby"]);
    h.ok("b", &["join", "lobby"]);
    h.ok("b", &["claim", "lobby", "src/a.rs"]);
    let o = h.run(
        "a",
        &[
            "session",
            "tool",
            "edit",
            "--path",
            "src/a.rs",
            "--passive-claims",
        ],
    );
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(
        text(&o).contains("src/a.rs"),
        "one line about the held path: {}",
        text(&o)
    );
}

#[test]
fn session_tool_refuses_an_unknown_class_and_a_path_that_is_not_repo_relative() {
    let h = Home::new();
    h.ok("a", &["join", "lobby"]);
    for args in [
        vec!["session", "tool", "frobnicate"],
        vec!["session", "tool", "edit", "--path", "/etc/hosts"],
        vec!["session", "tool", "edit", "--path", "../x"],
    ] {
        assert!(!h.run("a", &args).status.success(), "{args:?}");
    }
}

#[test]
fn session_stop_sets_the_machine_status_and_frees_passive_claims() {
    let h = Home::new();
    h.ok("a", &["join", "lobby"]);
    h.ok("watcher", &["join", "lobby"]);
    h.ok(
        "a",
        &[
            "session",
            "tool",
            "edit",
            "--path",
            "src/a.rs",
            "--passive-claims",
            "--machine-status",
        ],
    );
    assert!(
        status_of(&h, "a").starts_with("working (auto)"),
        "{}",
        status_of(&h, "a")
    );
    h.ok(
        "a",
        &["session", "stop", "--passive-claims", "--machine-status"],
    );
    assert!(
        status_of(&h, "a").starts_with("idle (auto)"),
        "{}",
        status_of(&h, "a")
    );
    assert!(
        !h.ok("a", &["claims", "lobby", "--mine"])
            .contains("src/a.rs")
    );
    h.ok("a", &["session", "stop", "--machine-status", "--waiting"]);
    assert!(
        status_of(&h, "a").starts_with("parked (auto)"),
        "{}",
        status_of(&h, "a")
    );
}

#[test]
fn session_stop_and_compact_write_the_checkpoint_with_classes_and_paths_only() {
    let h = Home::new();
    h.ok("a", &["join", "lobby"]);
    h.ok("a", &["post", "lobby", "working: parser"]);
    h.ok(
        "a",
        &[
            "session",
            "tool",
            "edit",
            "--path",
            "src/a.rs",
            "--checkpoint",
        ],
    );
    h.ok("a", &["session", "stop", "--checkpoint"]);
    let tasks = h.ok("b", &["tasks", "lobby"]);
    assert!(
        tasks.contains("machine checkpoint") && tasks.contains("src/a.rs"),
        "{tasks}"
    );
    let o = h.run("a", &["session", "compact", "--checkpoint"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(
        !text(&o).trim_start().starts_with('{'),
        "plain text: {}",
        text(&o)
    );
}

#[test]
fn session_start_takes_the_source_as_a_flag_and_a_compact_start_says_so() {
    let h = Home::new();
    h.ok("a", &["join", "lobby"]);
    h.ok("a", &["claim", "lobby", "src/a.rs"]);
    // the briefing header names a compaction, as the harness's own compact start does
    let compact = h.ok("a", &["session", "start", "--source", "compact"]);
    assert!(compact.contains("after compact"), "{compact}");
    assert!(compact.contains("you hold 1"), "{compact}");
    let fresh = h.ok("a", &["session", "start", "--source", "startup"]);
    assert!(!fresh.contains("after compact"), "{fresh}");
    for source in ["resume", "clear"] {
        h.ok("a", &["session", "start", "--source", source]);
    }
    // anything else is refused with the four names
    let bad = h.fail("a", &["session", "start", "--source", "whatever"]);
    assert!(bad.contains("startup, resume, clear, compact"), "{bad}");
}

#[test]
fn a_session_start_in_a_room_with_a_goal_carries_the_team_block_and_one_without_does_not() {
    let h = Home::new();
    h.ok("lead", &["join", "lobby"]);
    let before = h.ok("dev1", &["session", "start"]);
    assert!(
        !before.contains("[klatch team v1]"),
        "no goal, no team block: {before}"
    );
    h.ok("lead", &["goal", "lobby", "ship the parser"]);
    h.ok("lead", &["part", "lobby", "1", "write the lexer"]);
    // `proto/scripts/team` looks for this heading to tell whether the launch room has a goal
    let board = h.ok("lead", &["board", "lobby"]);
    assert!(board.lines().any(|l| l.starts_with("goals:")), "{board}");
    let launch = h.ok(
        "lead",
        &["convention", "--team", "--no-goal", "--room", "lobby"],
    );
    assert!(
        launch.starts_with("[klatch team v1] Work as a team"),
        "{launch}"
    );
    let after = h.ok("dev2", &["session", "start"]);
    assert!(after.contains("[klatch team v1]"), "{after}");
    assert!(after.contains("wait-part"), "{after}");
    // the full convention is there once as well, and the team block follows it, before the briefing (#3399)
    let at = |what: &str| {
        after
            .find(what)
            .unwrap_or_else(|| panic!("{what}: {after}"))
    };
    assert!(
        at("[klatch convention v7]") < at("[klatch team v1]")
            && at("[klatch team v1]") < at("[briefing lobby]"),
        "{after}"
    );
    assert_eq!(
        after.matches("[klatch convention v7]").count(),
        1,
        "{after}"
    );
}

#[test]
fn session_tool_and_stop_count_toward_the_members_time_as_the_hooks_do() {
    let h = Home::new();
    h.ok("a", &["join", "lobby"]);
    h.ok("a", &["session", "prompt"]);
    h.ok("a", &["session", "tool", "run"]);
    h.ok("a", &["session", "stop"]);
    let stats = h.ok("a", &["stats", "--me", "--json"]);
    // without a Stop run the split is "not measured" (no `time` object), so a hook-free harness would get no figures
    assert!(stats.contains("\"tool_calls\":1"), "{stats}");
}

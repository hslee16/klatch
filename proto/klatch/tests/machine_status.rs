//! The machine-derived member status (#1403): the PostToolUse and Stop hooks set the status shown by `who` and
//! the board from activity, so agents need not post `working:` and `parked:` lines. Fixture hook inputs run through
//! the real binary. The tool events carry a secret-looking sentinel in the command and the file content; it must
//! never be stored or shown.
mod common;

use common::*;

const SECRET: &str = "SENTINEL-sk-live-4242";

fn project(h: &Home) -> String {
    let p = h.0.join("proj");
    std::fs::create_dir_all(p.join(".git")).unwrap();
    p.to_str().unwrap().to_string()
}

fn run(h: &Home, who: &str, event: &str, extra: &str, flag: bool) {
    let proj = project(h);
    let payload =
        format!(r#"{{"session_id":"s-{who}","hook_event_name":"{event}","cwd":"{proj}"{extra}}}"#);
    let mut args = vec!["hook", "--event", event];
    if flag {
        args.push("--machine-status");
    }
    let o = hook_with_payload(h, Some(who), &payload, &args);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
}

fn tool(h: &Home, who: &str, flag: bool) {
    run(
        h,
        who,
        "PostToolUse",
        &format!(
            r#","tool_name":"Bash","tool_input":{{"command":"curl -H 'Authorization: {SECRET}' https://x"}},"tool_response":"{SECRET}""#
        ),
        flag,
    );
}

fn stop(h: &Home, who: &str, extra: &str) {
    run(h, who, "Stop", extra, true);
}

/// The status of `who` as bob sees it through `who` and the board.
fn seen(h: &Home, member: &str) -> String {
    let who = h.ok("bob", &["who", "lobby"]);
    let line = who
        .lines()
        .find(|l| l.starts_with(&format!("{member}\t")))
        .unwrap_or_else(|| panic!("no {member} in: {who}"))
        .to_string();
    let board = h.ok("bob", &["board", "lobby"]);
    format!("{line}\n{board}")
}

fn status_text(h: &Home, member: &str) -> Option<String> {
    let who = h.ok("bob", &["who", "lobby"]);
    let line = who
        .lines()
        .find(|l| l.starts_with(&format!("{member}\t")))?;
    line.split('\t')
        .find_map(|p| p.strip_prefix("status: "))
        .map(String::from)
}

fn setup(h: &Home) {
    h.ok("alice", &["join", "lobby"]);
    h.ok("bob", &["join", "lobby"]);
}

#[test]
fn the_first_tool_use_sets_working_marked_auto_on_who_and_the_board_and_posts_no_message() {
    let h = Home::new();
    setup(&h);
    let before = h.ok("bob", &["read", "lobby", "--peek"]);
    tool(&h, "alice", true);
    let s = seen(&h, "alice");
    assert!(
        status_text(&h, "alice").is_some_and(|t| t.starts_with("working (auto)")),
        "{s}"
    );
    assert!(s.contains("working (auto)"), "the board shows it too: {s}");
    assert_eq!(
        h.ok("bob", &["read", "lobby", "--peek"]),
        before,
        "the machine status posts no message"
    );
    assert!(!s.contains(SECRET) && !s.contains("curl"), "{s}");
}

#[test]
fn without_the_flag_nothing_is_written() {
    let h = Home::new();
    setup(&h);
    tool(&h, "alice", false);
    run(&h, "alice", "Stop", "", false);
    assert_eq!(status_text(&h, "alice"), None, "{}", seen(&h, "alice"));
}

#[test]
fn stop_sets_idle_and_a_declared_long_wait_sets_parked() {
    let h = Home::new();
    setup(&h);
    tool(&h, "alice", true);
    stop(&h, "alice", "");
    assert!(
        status_text(&h, "alice").is_some_and(|t| t.starts_with("idle (auto)")),
        "{}",
        seen(&h, "alice")
    );
    tool(&h, "alice", true);
    assert!(
        status_text(&h, "alice").is_some_and(|t| t.starts_with("working (auto)")),
        "the first tool call after idle sets working again"
    );
    stop(&h, "alice", r#","background_tasks":[{"id":"b1"}]"#);
    assert!(
        status_text(&h, "alice").is_some_and(|t| t.starts_with("parked (auto)")),
        "{}",
        seen(&h, "alice")
    );
}

#[test]
fn a_status_the_member_set_stays_through_tool_use_and_stop() {
    let h = Home::new();
    setup(&h);
    h.ok(
        "alice",
        &["status", "lobby", "parked: waiting on CI, back by 2h"],
    );
    tool(&h, "alice", true);
    stop(&h, "alice", "");
    tool(&h, "alice", true);
    assert!(
        status_text(&h, "alice").is_some_and(|t| t.starts_with("parked: waiting on CI")),
        "{}",
        seen(&h, "alice")
    );
}

#[test]
fn a_session_end_marks_done_once_with_or_without_the_machine_status_and_the_machine_never_posts() {
    let h = Home::new();
    setup(&h);
    tool(&h, "alice", true);
    let before = h.ok("bob", &["read", "lobby", "--peek"]);
    let payload = r#"{"session_id":"s-alice","hook_event_name":"SessionEnd","reason":"other"}"#;
    let o = hook_with_payload(
        &h,
        Some("alice"),
        payload,
        &["hook", "--event", "SessionEnd"],
    );
    assert!(o.status.success());
    let shown = status_text(&h, "alice").unwrap_or_default();
    assert!(shown.starts_with("done session ended"), "{shown}");
    assert!(!shown.contains("(auto)"), "{shown}");
    assert_eq!(h.ok("bob", &["read", "lobby", "--peek"]), before);
}

#[test]
fn a_tool_call_made_inside_a_subagent_is_not_the_parents_activity() {
    let h = Home::new();
    setup(&h);
    run(
        &h,
        "alice",
        "PostToolUse",
        r#","agent_id":"sub-1","tool_name":"Edit","tool_input":{"file_path":"x"}"#,
        true,
    );
    assert_eq!(status_text(&h, "alice"), None);
}

#[test]
fn a_burst_of_tool_calls_leaves_the_working_status_as_it_is_inside_the_window() {
    let h = Home::new();
    setup(&h);
    tool(&h, "alice", true);
    // the age beside the text moves with the clock, so compare the text alone
    let text = |h: &Home| {
        let t = status_text(h, "alice").unwrap();
        t.split(" (").take(2).collect::<Vec<_>>().join(" (")
    };
    let first = text(&h);
    for _ in 0..10 {
        tool(&h, "alice", true);
    }
    assert_eq!(text(&h), first);
    assert_eq!(first, "working (auto)");
}

/// The room messages a scripted session needs for the same observable state: four phases of work with a long wait and
/// an end. Without the machine status the agent announces each change itself (the convention words); with it the
/// hooks do, so only the two messages with content remain.
fn scripted_session(machine: bool) -> (usize, Vec<String>) {
    let h = Home::new();
    setup(&h);
    let mut states = Vec::new();
    let announce = |text: &str| {
        if !machine {
            h.ok("alice", &["post", "lobby", text]);
        }
    };
    h.ok(
        "alice",
        &["post", "lobby", "found a gap in the grammar, taking it"],
    );
    announce("working: grammar gap");
    tool(&h, "alice", machine);
    states.push(status_text(&h, "alice").unwrap_or_default());
    announce("checkpoint: grammar fixed, resume at tests");
    tool(&h, "alice", machine);
    announce("working: tests");
    tool(&h, "alice", machine);
    announce("parked: waiting on CI, back by 1h");
    if machine {
        stop(&h, "alice", r#","background_tasks":[{"id":"ci"}]"#);
    }
    states.push(status_text(&h, "alice").unwrap_or_default());
    announce("working: CI green");
    if machine {
        tool(&h, "alice", true);
    }
    announce("checkpoint: CI green, resume at the merge");
    h.ok("alice", &["post", "lobby", "grammar gap fixed and merged"]);
    if machine {
        stop(&h, "alice", "");
    }
    states.push(status_text(&h, "alice").unwrap_or_default());
    let log = h.ok("bob", &["read", "lobby", "--peek"]);
    let mine = log.lines().filter(|l| l.contains("alice")).count();
    (mine, states)
}

#[test]
fn a_scripted_session_needs_far_fewer_room_messages_with_the_machine_status() {
    let (without, _) = scripted_session(false);
    let (with, states) = scripted_session(true);
    println!("room messages for the scripted session: without {without}, with {with}");
    assert_eq!(with, 2, "only the two messages with content remain");
    assert!(without >= 8, "{without}");
    assert!(
        states[0].starts_with("working (auto)")
            && states[1].starts_with("parked (auto)")
            && states[2].starts_with("idle (auto)"),
        "the state a peer sees followed the session: {states:?}"
    );
}

/// The median wall time of `n` runs of one hook, in milliseconds.
fn median_ms(n: usize, mut one: impl FnMut()) -> u128 {
    let mut t: Vec<u128> = (0..n)
        .map(|_| {
            let start = std::time::Instant::now();
            one();
            start.elapsed().as_millis()
        })
        .collect();
    t.sort_unstable();
    t[t.len() / 2]
}

/// The cost of the hook (#2766): the Stop and PostToolUse hooks with the flag against without it, in a throwaway store.
/// The numbers print (`cargo test --test setup hook_latency -- --nocapture`); the bound is loose on purpose,
/// so a slow machine does not fail it, while a hook that starts to take seconds does.
#[test]
fn hook_latency_with_the_machine_status_flag_stays_small() {
    let h = Home::new();
    setup(&h);
    let mut results = Vec::new();
    for (name, flag) in [("without", false), ("with", true)] {
        let stop_ms = median_ms(7, || run(&h, "alice", "Stop", "", flag));
        let tool_ms = median_ms(7, || tool(&h, "alice", flag));
        eprintln!(
            "machine status hook latency {name} flag: Stop {stop_ms} ms, PostToolUse {tool_ms} ms (median of 7)"
        );
        results.push((stop_ms, tool_ms));
    }
    let (with_stop, with_tool) = results[1];
    assert!(with_stop < 3000 && with_tool < 3000, "{results:?}");
}

/// The hooks of the turn that posts `parked:` run after the post; they must not undo it (#3377).
#[test]
fn a_declared_park_outlives_its_turns_hooks_and_ends_at_the_next_prompt() {
    let h = Home::new();
    setup(&h);
    h.ok("alice", &["claim", "lobby", "src/x"]);
    h.ok(
        "alice",
        &["post", "lobby", "parked: waiting on CI, back by 2h"],
    );
    tool(&h, "alice", false);
    stop(&h, "alice", "");
    assert!(
        seen(&h, "alice").contains("parked, back in"),
        "{}",
        seen(&h, "alice")
    );
    run(
        &h,
        "alice",
        "UserPromptSubmit",
        r#","prompt":"go on""#,
        false,
    );
    assert!(
        !seen(&h, "alice").contains("parked, back in"),
        "{}",
        seen(&h, "alice")
    );
}

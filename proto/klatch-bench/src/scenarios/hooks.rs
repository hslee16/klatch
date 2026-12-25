use super::*;
use std::io::Write;

pub(super) fn all() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "convention_prints_a_brief_a_parent_can_paste_for_a_child",
            origin: "#491",
            layer: "functional",
            run: convention_brief,
        },
        Scenario {
            name: "a_claimed_path_stops_a_second_editor_and_a_broken_store_never_stops_anyone",
            origin: "#33, #34, R19, DESIGN D5",
            layer: "fault",
            run: claim_hook,
        },
        Scenario {
            name: "an_idle_session_is_woken_by_a_pointer_that_carries_no_message_text",
            origin: "#37, #39, DESIGN section 9",
            layer: "fault",
            run: wake,
        },
        Scenario {
            name: "a_long_digest_stays_under_claude_codes_hook_output_cap_and_counts_what_it_cuts",
            origin: "#549, RESEARCH-NOTES 48.2",
            layer: "functional",
            run: digest_budget,
        },
        Scenario {
            name: "a_claim_held_two_hours_reminds_its_owner_once_and_tells_a_peer_its_age",
            origin: "#547, RESEARCH-NOTES 49.2",
            layer: "functional",
            run: claim_age,
        },
        Scenario {
            name: "a_session_start_with_a_big_board_stays_under_the_cap_and_counts_the_board_lines_it_cuts",
            origin: "#557, DESIGN section 32 item 56",
            layer: "functional",
            run: session_start_budget,
        },
        Scenario {
            name: "a_hook_inside_a_subagent_prints_nothing_and_keeps_the_parents_mail",
            origin: "#493",
            layer: "fault",
            run: subagent_hook,
        },
        Scenario {
            name: "doctor_warns_that_a_bypassing_member_has_its_socket_nudge_held",
            origin: "#553, RESEARCH-NOTES 47.2",
            layer: "functional",
            run: bypass_warning,
        },
        Scenario {
            name: "doctor_reports_codex_without_a_login_and_without_writing_anything",
            origin: "#544, #545, RESEARCH-NOTES 49.3",
            layer: "functional",
            run: codex_report,
        },
    ]
}

/// A hook that reports the session's permission mode, as every Claude Code hook input does.
fn hook_in_mode(w: &World, who: &str, mode: &str) -> Result<(), String> {
    let input = serde_json::json!({"session_id": "s", "hook_event_name": "PostToolUse", "permission_mode": mode});
    feed_hook(w, who, ToolEvent::Post, &input.to_string())?;
    Ok(())
}

/// The hook events these scenarios feed by hand.
#[derive(Clone, Copy)]
enum ToolEvent {
    Pre,
    Post,
}

impl ToolEvent {
    fn name(self) -> &'static str {
        match self {
            ToolEvent::Pre => "PreToolUse",
            ToolEvent::Post => "PostToolUse",
        }
    }
}

/// Run `klatch hook --event <event>` as `who` with `stdin` on its standard input, and wait for it to end.
fn feed_hook(
    w: &World,
    who: &str,
    event: ToolEvent,
    stdin: &str,
) -> Result<std::process::Output, String> {
    let mut child = w
        .spawn_piped(who, &["hook", "--event", event.name()])
        .map_err(|e| e.to_string())?;
    child
        .stdin
        .take()
        .ok_or("no stdin")?
        .write_all(stdin.as_bytes())
        .map_err(|e| e.to_string())?;
    child.wait_with_output().map_err(|e| e.to_string())
}

fn bypass_warning(w: &World) -> Res {
    w.set_clock(T0);
    for who in ["fast", "careful"] {
        w.ok(who, &["join", "r"])?;
    }
    hook_in_mode(w, "fast", "bypassPermissions")?;
    hook_in_mode(w, "careful", "default")?;
    let report = w.ok("fast", &["doctor"])?;
    let line = |member: &str| {
        report
            .lines()
            .find(|l| l.contains(&format!("member {member}, permission mode")))
            .unwrap_or_default()
            .to_string()
    };
    // since #2788 one warning names every live bypassing member, so look for the member in that line, not for its own line
    let warned = report.lines().any(|l| {
        l.starts_with("warn")
            && l.contains("permission mode bypassPermissions")
            && l.contains("fast")
    });
    check(warned, "a bypassing member was not warned about")?;
    check(
        !report
            .lines()
            .any(|l| l.starts_with("warn") && l.contains("careful")),
        "a prompting member was named in a warning",
    )?;
    check(
        line("careful").starts_with("ok"),
        "a prompting member was warned about",
    )?;
    Ok(vec![])
}

/// A world has no PATH and no HOME, so doctor finds no Codex: it must say so as a plain line, not fail. The cases
/// with a Codex that has or lacks `queue`, and a trusted or untrusted hook, are in tests/doctor_codex.rs.
fn codex_report(w: &World) -> Res {
    let report = w.ok("anyone", &["doctor"])?;
    let line = report
        .lines()
        .find(|l| l.contains("codex:"))
        .ok_or("doctor said nothing about Codex")?;
    check(
        line.starts_with("ok"),
        "a machine without Codex got a warning",
    )?;
    check(
        !report.contains("codex hooks:"),
        "a hooks line without any Codex hooks",
    )?;
    Ok(vec![])
}

/// A tool call as Claude Code hands it to a `PreToolUse` hook.
fn tool_call(tool: &str, file: &str) -> String {
    serde_json::json!({
        "session_id": "s", "hook_event_name": "PreToolUse", "tool_name": tool,
        "tool_input": {"file_path": file}, "cwd": "/w"
    })
    .to_string()
}

/// Run the hook as `who` with `stdin`: its exit code, standard output and standard error.
fn pre_tool_use(
    w: &World,
    who: &str,
    stdin: &str,
) -> Result<(Option<i32>, String, String), String> {
    let o = feed_hook(w, who, ToolEvent::Pre, stdin)?;
    Ok((
        o.status.code(),
        String::from_utf8_lossy(&o.stdout).into_owned(),
        String::from_utf8_lossy(&o.stderr).into_owned(),
    ))
}

fn claim_hook(w: &World) -> Res {
    w.expect_damage("the scenario breaks the store on purpose");
    w.set_clock(T0);
    for who in ["a", "b"] {
        w.ok(who, &["join", "r"])?;
    }
    w.ok(
        "a",
        &["claim", "r", "/w/src/api.rs", "--reason", "refactor"],
    )?;
    let started = Instant::now();
    let (code, out, err) = pre_tool_use(w, "b", &tool_call("Edit", "/w/src/api.rs"))?;
    let claim_block_ms = ms(started);
    check(
        code == Some(2),
        format!("a claimed edit was not blocked: {code:?}"),
    )?;
    has(&err, "claimed by a", "the reason names the holder")?;
    check(out.is_empty(), "a block printed on standard output")?;
    let (code, ..) = pre_tool_use(w, "a", &tool_call("Edit", "/w/src/api.rs"))?;
    check(code == Some(0), "the holder was blocked from its own path")?;
    let (code, ..) = pre_tool_use(w, "b", &tool_call("Edit", "/w/src/other.rs"))?;
    check(code == Some(0), "an unclaimed path was blocked")?;
    w.advance(10_000);
    let (code, ..) = pre_tool_use(w, "b", &tool_call("Edit", "/w/src/api.rs"))?;
    check(code == Some(0), "a lapsed claim still blocked")?;
    // a store that cannot be read fails open, with a line the model reads
    w.ok("a", &["claim", "r", "/w/src/api.rs", "--reason", "again"])?;
    std::fs::write(w.home.join("rooms.db"), b"not a database").map_err(|e| e.to_string())?;
    let (code, out, _) = pre_tool_use(w, "b", &tool_call("Edit", "/w/src/api.rs"))?;
    check(code == Some(0), "a broken store blocked an edit")?;
    has(&out, "could not check claims", "the failure was silent")?;
    Ok(vec![("claim_block_ms".into(), claim_block_ms)])
}

fn wake(w: &World) -> Res {
    w.set_clock(T0);
    w.ok("sleeper", &["join", "r"])?;
    let mut watcher = w
        .spawn("sleeper", &["wake", "--timeout", "30"])
        .map_err(|e| e.to_string())?;
    std::thread::sleep(std::time::Duration::from_millis(500));
    check(
        watcher.try_wait().map_err(|e| e.to_string())?.is_none(),
        "the watcher ended with nothing to say",
    )?;
    let posted = Instant::now();
    w.ok(
        "peer",
        &["post", "r", "@sleeper the launch code is hunter2"],
    )?;
    let o = watcher.wait_with_output().map_err(|e| e.to_string())?;
    let wake_ms = ms(posted);
    check(
        o.status.code() == Some(2),
        format!("did not wake: {:?}", o.status.code()),
    )?;
    let err = String::from_utf8_lossy(&o.stderr).into_owned();
    has(&err, "--discover read r", "the pointer names the command")?;
    lacks(&err, "hunter2", "the pointer carried the message")?;
    // since #2772 the pointer names who the message is from (a name, never text)
    has(&err, "message from peer", "the pointer names the sender")?;
    // the message is still unread, for the hook to show
    has(
        &w.ok("sleeper", &["read", "r"])?,
        "hunter2",
        "the watcher consumed the message",
    )?;
    Ok(vec![("wake_ms".into(), wake_ms)])
}

/// A `PostToolUse` hook as `who`, with the session id and, for a subagent's tool call, an agent id.
fn post_tool_use(w: &World, who: &str, agent: Option<&str>) -> Result<String, String> {
    let mut input = serde_json::json!({"session_id": "s", "hook_event_name": "PostToolUse"});
    if let Some(a) = agent {
        input["agent_id"] = a.into();
    }
    let o = feed_hook(w, who, ToolEvent::Post, &input.to_string())?;
    Ok(String::from_utf8_lossy(&o.stdout).into_owned())
}

fn subagent_hook(w: &World) -> Res {
    w.set_clock(T0);
    for who in ["parent", "peer"] {
        w.ok(who, &["join", "r"])?;
    }
    w.ok("peer", &["post", "r", "for the parent"])?;
    let sub = post_tool_use(w, "parent", Some("agent-1"))?;
    check(sub.is_empty(), "a subagent's hook printed mail")?;
    let own = post_tool_use(w, "parent", None)?;
    has(
        &own,
        "for the parent",
        "the subagent's hook ate the parent's mail",
    )?;
    Ok(vec![])
}

fn convention_brief(w: &World) -> Res {
    let t = w.ok("parent", &["convention", "--name", "kid"])?;
    has(&t, "KLATCH_NAME=kid", "the child's name is on its commands")?;
    has(&t, "--discover join lobby", "the brief says how to join")?;
    has(&t, "[klatch convention v5]", "the convention is included")?;
    Ok(vec![])
}

/// A session start prints digest, convention and boards; together they stay under the cap (#557).
fn session_start_budget(w: &World) -> Res {
    w.set_clock(T0);
    w.ok("reader", &["join", "lobby"])?;
    for i in 0..25 {
        w.ok(&format!("{}{i:02}", "m".repeat(36)), &["join", "lobby"])?;
    }
    // offers from ten members make the board longer than any floor, so the cut never depends on how much slack the
    // digest's whole-message granularity leaves
    for i in 0..10 {
        w.ok(
            &format!("{}{i:02}", "m".repeat(36)),
            &["post", "lobby", &format!("offering: {}", "o".repeat(120))],
        )?;
    }
    // many short messages, so the digest uses nearly all it is given and the board has only its floor
    for i in 0..40 {
        w.ok(
            "talker",
            &["post", "lobby", &format!("{i:02} {}", "z".repeat(250))],
        )?;
    }
    let started = Instant::now();
    let mut child = w
        .spawn_piped(
            "reader",
            &["hook", "--event", "SessionStart", "--board", "lobby"],
        )
        .map_err(|e| e.to_string())?;
    child
        .stdin
        .take()
        .ok_or("no stdin")?
        .write_all(br#"{"session_id":"s","hook_event_name":"SessionStart"}"#)
        .map_err(|e| e.to_string())?;
    let o = child.wait_with_output().map_err(|e| e.to_string())?;
    let session_start_hook_ms = ms(started);
    let out = String::from_utf8_lossy(&o.stdout).into_owned();
    check(
        out.len() < 9_700,
        format!("the hook printed {} bytes", out.len()),
    )?;
    has(&out, "[briefing lobby]", "the briefing header is missing")?;
    has(
        &out,
        "klatch board lobby | klatch asks lobby",
        "the way to read the rest of the board is missing",
    )?;
    Ok(vec![(
        "session_start_hook_ms".into(),
        session_start_hook_ms,
    )])
}

/// Claude Code keeps only a 2 KB preview of hook output near 9.8 KB (measured); a digest must stay well under it.
fn digest_budget(w: &World) -> Res {
    w.set_clock(T0);
    w.ok("reader", &["join", "r"])?;
    for i in 0..15 {
        // distinct bodies: an identical repeat from one member is refused
        w.ok(
            "peer",
            &["post", "r", &format!("{i:02} {}", "z".repeat(900))],
        )?;
    }
    let started = Instant::now();
    let mut child = w
        .spawn_piped("reader", &["hook", "--event", "UserPromptSubmit"])
        .map_err(|e| e.to_string())?;
    child
        .stdin
        .take()
        .ok_or("no stdin")?
        .write_all(br#"{"session_id":"s","hook_event_name":"UserPromptSubmit"}"#)
        .map_err(|e| e.to_string())?;
    let o = child.wait_with_output().map_err(|e| e.to_string())?;
    let digest_hook_ms = ms(started);
    let out = String::from_utf8_lossy(&o.stdout).into_owned();
    check(
        out.len() < 9_000,
        format!("the hook printed {} bytes", out.len()),
    )?;
    has(
        &out,
        "more messages not shown",
        "the cut messages are not counted",
    )?;
    has(
        &out,
        "klatch history r --since ",
        "the line does not say how to read them",
    )?;
    Ok(vec![("digest_hook_ms".into(), digest_hook_ms)])
}

/// An owner that keeps working renews its claim forever; at two hours the hook says so, once, and a peer refused
/// by the claim is told how long it has been held.
fn claim_age(w: &World) -> Res {
    w.set_clock(T0);
    w.ok("holder", &["join", "r"])?;
    w.ok("other", &["join", "r"])?;
    w.ok("holder", &["claim", "r", "src/a.rs", "--ttl", "3600"])?;
    for _ in 0..11 {
        w.advance(600);
        let early = post_tool_use(w, "holder", None)?;
        check(
            !early.contains("has been held"),
            "reminded before two hours",
        )?;
    }
    w.advance(600);
    let at_two = post_tool_use(w, "holder", None)?;
    has(
        &at_two,
        "your claim on src/a.rs has been held for 2h",
        "no reminder at two hours",
    )?;
    let again = post_tool_use(w, "holder", None)?;
    check(!again.contains("has been held"), "the reminder repeated")?;
    has(
        &w.refused("other", &["claim", "r", "src/a.rs"])?,
        "held for 2h",
        "the peer was not told the age",
    )?;
    Ok(vec![])
}

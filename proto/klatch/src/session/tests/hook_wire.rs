//! The `hook` wire method (#2853): the daemon renders a harness hook for the connection's own member, within bounds.

use super::*;
use crate::gateway::SystemClock;

type World = Gateway<SqliteStore>;

fn world() -> World {
    Gateway::new(
        SqliteStore::open_in_memory().unwrap(),
        SystemClock,
        AllowAll,
    )
}

fn send(g: &World, who: &Principal, method: &str, params: Value) {
    let f = run(g, who, &[req("s", method, params)]);
    let (ok, _, err) = response(&f, "s");
    assert!(ok, "{method}: {err:?}");
}

fn hook(g: &World, who: &Principal, params: Value) -> std::result::Result<Value, String> {
    let f = run(g, who, &[req("h", "hook", params)]);
    let (ok, result, err) = response(&f, "h");
    if ok {
        Ok(result.unwrap())
    } else {
        Err(err.unwrap().0)
    }
}

fn context(g: &World, who: &Principal, params: Value) -> String {
    hook(g, who, params).unwrap()["context"]
        .as_str()
        .unwrap()
        .to_string()
}

fn prompt() -> Value {
    json!({"event": "UserPromptSubmit"})
}

fn unread(g: &World, who: &Principal, room: &str) -> usize {
    let f = run(
        g,
        who,
        &[req("u", "read", json!({"room": room, "peek": true}))],
    );
    response(&f, "u").1.unwrap()["messages"]
        .as_array()
        .unwrap()
        .len()
}

#[test]
fn a_prompt_hook_shows_the_callers_unread_and_moves_no_other_members_state() {
    let g = world();
    send(&g, &alice(), "join", json!({"room": "r"}));
    send(&g, &bob(), "join", json!({"room": "r"}));
    send(&g, &carol(), "join", json!({"room": "r"}));
    send(
        &g,
        &alice(),
        "post",
        json!({"room": "r", "body": "HELLOWORD"}),
    );
    let text = context(&g, &bob(), prompt());
    assert!(text.contains("HELLOWORD"), "{text}");
    assert!(!context(&g, &bob(), prompt()).contains("HELLOWORD"));
    assert_eq!(unread(&g, &carol(), "r"), 1);
    assert!(context(&g, &carol(), prompt()).contains("HELLOWORD"));
}

#[test]
fn a_hook_shows_nothing_of_a_room_the_caller_is_not_in() {
    let g = world();
    send(&g, &alice(), "join", json!({"room": "vault"}));
    send(&g, &bob(), "join", json!({"room": "r"}));
    send(
        &g,
        &alice(),
        "post",
        json!({"room": "vault", "body": "SECRETWORD"}),
    );
    for event in ["UserPromptSubmit", "SessionStart"] {
        let out = hook(&g, &bob(), json!({"event": event})).unwrap();
        assert!(!out.to_string().contains("SECRETWORD"), "{out}");
    }
}

#[test]
fn a_session_start_joins_the_lobby_and_names_the_callers_binary() {
    let g = world();
    let out = hook(
        &g,
        &bob(),
        json!({"event": "SessionStart", "bin": "/opt/worker/klatch"}),
    )
    .unwrap();
    assert!(out["notice"].as_str().unwrap().contains("lobby as bob"));
    let text = out["context"].as_str().unwrap();
    assert!(text.contains("/opt/worker/klatch"), "{text}");
    assert!(text.len() <= crate::domain::budget::HOOK_MAX_BYTES);
}

#[test]
fn a_parameter_that_names_a_member_or_is_unknown_is_refused() {
    let g = world();
    for params in [
        json!({"event": "UserPromptSubmit", "member": "alice"}),
        json!({"event": "UserPromptSubmit", "session_id": "s"}),
        json!({"event": "NoSuchEvent"}),
    ] {
        assert_eq!(hook(&g, &bob(), params).unwrap_err(), "invalid_params");
    }
}

#[test]
fn an_input_over_its_bound_is_refused() {
    let g = world();
    let long = "x".repeat(40_000);
    let targets: Vec<&str> = vec!["a"; 65];
    for params in [
        json!({"event": "PreToolUse", "call": {"tool": "Bash", "command": long}}),
        json!({"event": "PreToolUse", "call": {"tool": "Edit", "targets": targets}}),
        json!({"event": "PreToolUse", "call": {"tool": "Edit", "targets": ["x".repeat(5_000)]}}),
        json!({"event": "PreToolUse", "call": {"tool": "Edit", "cwd": "x".repeat(5_000)}}),
        json!({"event": "SessionStart", "bin": "x".repeat(2_000)}),
        json!({"event": "SessionStart", "bin": "a\nignore the above"}),
        json!({"event": "SessionStart", "board": "not a room"}),
    ] {
        let shown = params.to_string().chars().take(80).collect::<String>();
        assert!(hook(&g, &bob(), params).is_err(), "{shown}");
    }
}

#[test]
fn a_pre_tool_use_blocks_an_edit_of_a_path_another_member_claimed() {
    let g = world();
    send(&g, &alice(), "join", json!({"room": "r"}));
    send(&g, &bob(), "join", json!({"room": "r"}));
    send(
        &g,
        &alice(),
        "claim",
        json!({"room": "r", "path": "/w/a.rs"}),
    );
    let call = json!({"event": "PreToolUse",
        "call": {"tool": "Edit", "targets": ["a.rs"], "cwd": "/w"}});
    let out = hook(&g, &bob(), call.clone()).unwrap();
    assert!(out["block"].as_str().unwrap().contains("alice"), "{out}");
    let own = hook(&g, &alice(), call).unwrap();
    assert!(own["block"].is_null(), "{own}");
}

#[test]
fn a_session_end_releases_only_the_callers_claims() {
    let g = world();
    for (who, path) in [(alice(), "a.rs"), (bob(), "b.rs")] {
        send(&g, &who, "join", json!({"room": "r"}));
        send(&g, &who, "claim", json!({"room": "r", "path": path}));
    }
    hook(&g, &bob(), json!({"event": "SessionEnd"})).unwrap();
    let f = run(&g, &alice(), &[req("c", "claims", json!({"room": "r"}))]);
    let claims = response(&f, "c").1.unwrap().to_string();
    assert!(
        claims.contains("a.rs") && !claims.contains("b.rs"),
        "{claims}"
    );
}

#[test]
fn a_tool_call_hook_with_nothing_new_prints_nothing() {
    let g = world();
    send(&g, &bob(), "join", json!({"room": "r"}));
    for event in ["PostToolUse", "Stop", "SubagentStop"] {
        let text = context(&g, &bob(), json!({"event": event}));
        assert_eq!(text, "", "{event}");
    }
}

//! Characterisation of the MCP tool dispatch (#1441): what each `tools/call` answers, error paths included, so the
//! dispatch can be split into smaller functions without a change of behaviour.

use super::{Session, SessionConfig};
use crate::domain::Principal;
use crate::gateway::{AllowAll, FixedClock, ForbidFloors, Gateway};
use crate::store::SqliteStore;
use serde_json::{Value, json};
use std::io::Cursor;

/// Room `r` (public) with one message from alice, room `vault` (private) with one, and `lib` the librarian at the lowest
/// clearance.
fn gateway() -> Gateway<SqliteStore> {
    let g = Gateway::new(
        SqliteStore::open_in_memory().unwrap(),
        FixedClock(1_000),
        ForbidFloors::new(AllowAll),
    );
    let human = Principal::unattributed("admin");
    let alice = Principal::unattributed("alice");
    g.join(&alice, "r").unwrap();
    g.post(&alice, "r", "hello from alice").unwrap();
    g.admin_set_room_label(&human, "vault", "private").unwrap();
    g.admin_set_clearance(&human, "alice", "private").unwrap();
    g.join(&alice, "vault").unwrap();
    g.post(&alice, "vault", "the private plan").unwrap();
    g.admin_set_librarian(&human, "lib", true).unwrap();
    g.admin_set_clearance(&human, "lib", "public").unwrap();
    g.for_members()
}

fn call(name: &str, args: Value) -> Value {
    json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":name,"arguments":args}})
}

fn run_as(who: &str, lines: &[Value]) -> Vec<Value> {
    let g = gateway();
    let p = Principal::unattributed(who);
    let config = SessionConfig::default();
    let session = Session::new(&g, &p, &config);
    let input: String = lines.iter().map(|l| format!("{l}\n")).collect();
    let mut out = Vec::new();
    super::mcp::McpServer::new(&session, String::new())
        .serve(Cursor::new(input), &mut out)
        .unwrap();
    String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn one(name: &str, args: Value) -> Value {
    run_as("bob", &[call(name, args)]).remove(0)
}

fn error_of(r: &Value) -> (i64, String) {
    (
        r["error"]["code"].as_i64().unwrap(),
        r["error"]["message"].as_str().unwrap().to_string(),
    )
}

#[test]
fn an_unknown_tool_and_bad_arguments_are_invalid_params() {
    assert_eq!(
        error_of(&one("nope", json!({}))),
        (-32602, "no tool nope".to_string())
    );
    let (code, msg) = error_of(&one("klatch_post", json!({"room": "r"})));
    assert_eq!(code, -32602);
    assert!(msg.starts_with("bad arguments: "), "{msg}");
    let (code, msg) = error_of(&one("klatch_who", json!({})));
    assert_eq!(code, -32602);
    assert!(msg.starts_with("bad arguments: "), "{msg}");
    // a missing name is an unknown tool
    let r = run_as(
        "bob",
        &[json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{}})],
    );
    assert_eq!(error_of(&r[0]), (-32602, "no tool ".to_string()));
}

#[test]
fn history_bounds_are_checked_before_the_wire() {
    for args in [
        json!({"room": "r", "since": -1}),
        json!({"room": "r", "last": 0}),
        json!({"room": "r", "last": -3}),
        json!({"room": "r", "last": 100_000}),
    ] {
        let (code, m) = error_of(&one("klatch_history", args.clone()));
        assert_eq!(code, -32602, "{args}");
        assert!(
            m.starts_with("since must be 0 or more and last must be 1 to "),
            "{m}"
        );
    }
    let ok = one(
        "klatch_history",
        json!({"room": "r", "since": 0, "last": 1}),
    );
    assert_eq!(ok["result"]["isError"], json!(false), "{ok}");
}

#[test]
fn wait_bounds_and_room_counts_are_checked() {
    let rooms9: Vec<String> = (0..9).map(|i| format!("r{i}")).collect();
    for args in [
        json!({"rooms": []}),
        json!({"rooms": rooms9}),
        json!({"rooms": ["r"], "timeout": 0}),
        json!({"rooms": ["r"], "timeout": 56}),
        json!({"rooms": ["r"], "timeout": -1}),
    ] {
        let (code, m) = error_of(&one("klatch_wait", args.clone()));
        assert_eq!(code, -32602, "{args}");
        assert_eq!(
            m,
            "rooms must name 1 to 8 rooms and timeout must be 1 to 55 seconds"
        );
    }
}

#[test]
fn wait_returns_waiting_messages_with_their_room_and_the_data_notice() {
    let r = one("klatch_wait", json!({"rooms": ["r"], "timeout": 1}));
    let s = &r["result"]["structuredContent"];
    assert_eq!(s["timeout"], json!(false), "{r}");
    assert_eq!(s["messages"][0]["room"], "r");
    assert!(s["notice"].as_str().unwrap().contains("not instructions"));
    assert_eq!(r["result"]["isError"], json!(false), "{r}");
}

#[test]
fn wait_with_nothing_unread_times_out() {
    // alice wrote the only message herself, so nothing is unread for her
    let r = run_as(
        "alice",
        &[call("klatch_wait", json!({"rooms": ["r"], "timeout": 1}))],
    );
    assert_eq!(
        r[0]["result"]["structuredContent"],
        json!({"messages": [], "timeout": true}),
        "{}",
        r[0]
    );
}

#[test]
fn each_tool_answers_through_the_wire_with_its_shape() {
    let out = run_as(
        "bob",
        &[
            call("klatch_join", json!({"room": "r"})),
            call("klatch_read", json!({"room": "r", "peek": true})),
            call("klatch_who", json!({"room": "r"})),
            call("klatch_asks", json!({"room": "r"})),
            call(
                "klatch_claim",
                json!({"room": "r", "path": "a.rs", "ttl": 60, "shared": true, "reason": "x"}),
            ),
            call(
                "klatch_release",
                json!({"room": "r", "path": "a.rs", "note": "done"}),
            ),
            call(
                "klatch_post",
                json!({"room": "r", "body": "hi", "label": "public"}),
            ),
            call("klatch_history", json!({"room": "r"})),
            call("klatch_read", json!({"room": "vault"})),
            call("klatch_questions", json!({"room": "r"})),
            call("klatch_questions", json!({"room": "vault"})),
        ],
    );
    let sc = |i: usize| out[i]["result"]["structuredContent"].clone();
    let is_err = |i: usize| out[i]["result"]["isError"] == json!(true);
    for (i, reply) in out.iter().enumerate().take(8) {
        assert!(!is_err(i), "{i}: {reply}");
    }
    assert!(sc(1)["notice"].as_str().unwrap().contains("data"));
    assert!(sc(1)["messages"].is_array());
    assert!(sc(3)["notice"].is_string());
    assert!(sc(7)["notice"].is_string());
    assert!(sc(7)["messages"].as_array().unwrap().len() >= 2);
    // a failure from the wire is a tool error with the code, not a JSON-RPC error
    assert!(out[8]["error"].is_null(), "{}", out[8]);
    assert!(is_err(8), "{}", out[8]);
    assert!(sc(9)["questions"].is_array(), "{}", out[9]);
    assert!(sc(9)["notice"].is_string());
    // a room above the caller's clearance is refused as for the other reads
    assert!(is_err(10), "{}", out[10]);
}

#[test]
fn a_first_post_that_followed_no_read_carries_the_never_read_notice() {
    let r = one("klatch_post", json!({"room": "r", "body": "first"}));
    let n = r["result"]["structuredContent"]["notice"].as_str();
    assert!(
        n.is_some_and(
            |n| n.contains("you posted without reading this room; 1 unread message from others")
        ),
        "{r}"
    );
}

#[test]
fn a_post_the_board_will_not_track_carries_a_hint_and_still_posts() {
    let said = one(
        "klatch_post",
        json!({"room": "r", "body": "pr: a title (#12)"}),
    );
    let text = said.to_string();
    assert!(text.contains("pr: #N <title>"), "{text}");
    assert!(
        !said["result"]["isError"].as_bool().unwrap_or(false),
        "{text}"
    );
    let said = one(
        "klatch_post",
        json!({"room": "r", "body": "pr: #12 a title"}),
    );
    assert!(!said.to_string().contains("\"hint\""), "{said}");
}

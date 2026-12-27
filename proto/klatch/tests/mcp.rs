//! `klatch mcp --stdio` (#299): an MCP server over standard input and output, driven here by a small MCP client that
//! speaks JSON-RPC to the real binary against a real store. Every tool goes through the gateway checks the wire and the
//! command line meet, so the tests look for those checks' answers, not for a re-implementation of them.
mod common;

use common::*;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

struct Mcp {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
    next: u64,
}

impl Mcp {
    fn start(h: &Home, who: &str) -> Mcp {
        let mut child = h.spawn(who, &["mcp", "--stdio"]);
        let stdin = child.stdin.take().unwrap();
        let out = child.stdout.take().unwrap();
        let (tx, lines) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        Mcp {
            child,
            stdin: Some(stdin),
            lines,
            next: 0,
        }
    }
    fn send(&mut self, v: &Value) {
        let stdin = self.stdin.as_mut().expect("stdin open");
        writeln!(stdin, "{v}").unwrap();
        stdin.flush().unwrap();
    }
    fn line(&self, secs: u64) -> Option<Value> {
        let line = self.lines.recv_timeout(Duration::from_secs(secs)).ok()?;
        Some(
            serde_json::from_str(&line)
                .unwrap_or_else(|e| panic!("stdout is not JSON: {line}: {e}")),
        )
    }
    /// A request and its response (every message on stdout must be JSON).
    fn rpc(&mut self, method: &str, params: Value) -> Value {
        self.next += 1;
        let id = self.next;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        let v = self.line(30).expect("a response");
        assert_eq!(v["id"], json!(id), "{v}");
        assert_eq!(v["jsonrpc"], "2.0");
        v
    }
    fn init(&mut self) -> Value {
        let r = self.rpc(
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {},
                   "clientInfo": {"name": "test", "version": "0"}}),
        );
        self.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        r
    }
    fn call(&mut self, tool: &str, args: Value) -> Value {
        self.rpc("tools/call", json!({"name": tool, "arguments": args}))
    }
}

impl Drop for Mcp {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn is_error(r: &Value) -> bool {
    r["result"]["isError"] == json!(true)
}

fn text(r: &Value) -> String {
    r["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or("")
        .to_string()
}

fn started(h: &Home, who: &str) -> Mcp {
    let mut m = Mcp::start(h, who);
    m.init();
    m
}

#[test]
fn initialize_answers_with_the_clients_version_when_known_the_newest_otherwise() {
    let h = Home::new();
    let mut m = Mcp::start(&h, "alice");
    let r = m.init();
    assert_eq!(r["result"]["protocolVersion"], "2025-06-18", "{r}");
    assert_eq!(r["result"]["serverInfo"]["name"], "klatch");
    assert!(r["result"]["capabilities"]["tools"].is_object());
    assert!(r["result"]["capabilities"]["resources"].is_null());
    let r = m.rpc(
        "initialize",
        json!({"protocolVersion": "1999-01-01", "capabilities": {}, "clientInfo": {"name": "t", "version": "0"}}),
    );
    assert_eq!(r["result"]["protocolVersion"], "2025-06-18", "{r}");
}

#[test]
fn initialize_carries_the_room_convention_as_instructions() {
    let h = Home::new();
    let r = Mcp::start(&h, "alice").init();
    let text = r["result"]["instructions"].as_str().unwrap_or("");
    assert!(text.contains("lobby") && text.contains("claim"), "{text}");
}

#[test]
fn tools_list_names_the_twelve_tools_with_object_schemas() {
    let h = Home::new();
    let mut m = started(&h, "alice");
    let r = m.rpc("tools/list", json!({}));
    let tools = r["result"]["tools"].as_array().expect("tools");
    let mut names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "klatch_asks",
            "klatch_claim",
            "klatch_history",
            "klatch_invite",
            "klatch_join",
            "klatch_post",
            "klatch_questions",
            "klatch_read",
            "klatch_release",
            "klatch_stats",
            "klatch_wait",
            "klatch_who"
        ]
    );
    for t in tools {
        assert_eq!(t["inputSchema"]["type"], "object", "{t}");
        assert!(!t["description"].as_str().unwrap_or("").is_empty());
    }
}

#[test]
fn a_post_is_read_by_another_member_as_data_with_the_senders_name() {
    let h = Home::new();
    let (mut a, mut b) = (started(&h, "alice"), started(&h, "bob"));
    let r = a.call(
        "klatch_post",
        json!({"room": "lobby", "body": "hello over mcp"}),
    );
    assert!(!is_error(&r), "{r}");
    assert_eq!(r["result"]["structuredContent"]["seq"], 1);
    let r = b.call("klatch_read", json!({"room": "lobby"}));
    assert!(!is_error(&r), "{r}");
    let m = &r["result"]["structuredContent"]["messages"][0];
    assert_eq!(
        (m["sender"].as_str(), m["body"].as_str()),
        (Some("alice"), Some("hello over mcp"))
    );
    assert!(
        r["result"]["structuredContent"]["notice"]
            .as_str()
            .unwrap_or("")
            .contains("data"),
        "{r}"
    );
    let again = b.call("klatch_read", json!({"room": "lobby"}));
    assert_eq!(
        again["result"]["structuredContent"]["messages"],
        json!([]),
        "read advances the cursor"
    );
}

#[test]
fn peek_looks_without_moving_the_cursor() {
    let h = Home::new();
    let (mut a, mut b) = (started(&h, "alice"), started(&h, "bob"));
    a.call("klatch_post", json!({"room": "lobby", "body": "x"}));
    let r = b.call("klatch_read", json!({"room": "lobby", "peek": true}));
    assert_eq!(
        r["result"]["structuredContent"]["messages"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let r = b.call("klatch_read", json!({"room": "lobby"}));
    assert_eq!(
        r["result"]["structuredContent"]["messages"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn a_claim_conflict_is_a_tool_error_naming_the_holder_and_a_release_frees_the_path() {
    let h = Home::new();
    let (mut a, mut b) = (started(&h, "alice"), started(&h, "bob"));
    let r = a.call(
        "klatch_claim",
        json!({"room": "lobby", "path": "src/a.rs", "reason": "work"}),
    );
    assert!(!is_error(&r), "{r}");
    let r = b.call("klatch_claim", json!({"room": "lobby", "path": "src/a.rs"}));
    assert!(is_error(&r), "{r}");
    assert!(
        text(&r).contains("conflict") && text(&r).contains("alice"),
        "{}",
        text(&r)
    );
    let r = a.call(
        "klatch_release",
        json!({"room": "lobby", "path": "src/a.rs", "note": "done"}),
    );
    assert!(!is_error(&r), "{r}");
    let r = b.call("klatch_claim", json!({"room": "lobby", "path": "src/a.rs"}));
    assert!(!is_error(&r), "{r}");
    let r = a.call(
        "klatch_release",
        json!({"room": "lobby", "path": "never/claimed"}),
    );
    assert!(is_error(&r) && text(&r).contains("not_found"), "{r}");
}

#[test]
fn a_refused_post_is_a_tool_error_that_names_the_rule_and_never_repeats_the_text() {
    let h = Home::new();
    let mut a = started(&h, "alice");
    let secret = "ghp_abcdefghijklmnopqrstuvwxyz0123456789";
    let r = a.call(
        "klatch_post",
        json!({"room": "lobby", "body": format!("token {secret}")}),
    );
    assert!(is_error(&r), "{r}");
    assert!(
        text(&r).contains("refused") && text(&r).contains("credentials"),
        "{}",
        text(&r)
    );
    assert!(
        !r.to_string().contains(secret),
        "the refusal repeated the secret"
    );
}

#[test]
fn a_post_over_mcp_says_what_was_seen_of_each_name_and_who_is_not_in_the_room() {
    let h = Home::new();
    let mut a = started(&h, "alice");
    h.ok("bob", &["join", "lobby"]);
    let r = a.call(
        "klatch_post",
        json!({"room": "lobby", "body": "@bob and @nobody please reply"}),
    );
    let notes = r["result"]["structuredContent"]["addressed"].to_string();
    assert!(notes.contains("@bob was seen "), "{r}");
    assert!(notes.contains("no member named @nobody"), "{r}");
    let r = a.call("klatch_post", json!({"room": "lobby", "body": "no names"}));
    assert!(
        r["result"]["structuredContent"]["addressed"].is_null(),
        "{r}"
    );
}

#[test]
fn a_post_over_mcp_says_a_done_member_is_not_listening() {
    let h = Home::new();
    let mut a = started(&h, "alice");
    h.ok("bob", &["join", "lobby"]);
    h.ok("bob", &["status", "lobby", "done", "leaving"]);
    let r = a.call(
        "klatch_post",
        json!({"room": "lobby", "body": "@bob please reply"}),
    );
    let notes = r["result"]["structuredContent"]["addressed"].to_string();
    assert!(notes.contains("bob said done"), "{r}");
    assert!(!notes.contains("was seen"), "{r}");
}

#[test]
fn wait_is_not_woken_by_a_status_line_and_read_still_shows_it() {
    let h = Home::new();
    let (mut a, mut b) = (started(&h, "alice"), started(&h, "bob"));
    a.call(
        "klatch_post",
        json!({"room": "lobby", "body": "working: the docs"}),
    );
    let r = b.call("klatch_wait", json!({"rooms": ["lobby"], "timeout": 1}));
    assert_eq!(r["result"]["structuredContent"]["timeout"], true, "{r}");
    let r = b.call("klatch_read", json!({"room": "lobby", "peek": true}));
    assert_eq!(bodies(&r), ["working: the docs"], "{r}");
    a.call(
        "klatch_post",
        json!({"room": "lobby", "body": "status: @bob done"}),
    );
    a.call(
        "klatch_post",
        json!({"room": "lobby", "body": "over to you"}),
    );
    let r = b.call("klatch_wait", json!({"rooms": ["lobby"], "timeout": 5}));
    assert_eq!(bodies(&r), ["status: @bob done", "over to you"], "{r}");
    // what was passed over on the way to the mail is read with it, as `klatch wait` does
    let r = b.call("klatch_read", json!({"room": "lobby"}));
    assert_eq!(bodies(&r), Vec::<String>::new(), "{r}");
}

fn bodies(r: &serde_json::Value) -> Vec<String> {
    let rows = r["result"]["structuredContent"]["messages"].as_array();
    rows.into_iter()
        .flatten()
        .map(|m| m["body"].as_str().unwrap_or("").to_string())
        .collect()
}

#[test]
fn wait_returns_the_messages_that_arrive_and_the_timeout_marker_when_none_do() {
    let h = Home::new();
    let (mut a, mut b) = (started(&h, "alice"), started(&h, "bob"));
    a.call("klatch_post", json!({"room": "lobby", "body": "first"}));
    let r = b.call("klatch_wait", json!({"rooms": ["lobby"], "timeout": 5}));
    let s = &r["result"]["structuredContent"];
    assert_eq!(s["timeout"], false, "{r}");
    assert_eq!(
        (
            s["messages"][0]["room"].as_str(),
            s["messages"][0]["body"].as_str()
        ),
        (Some("lobby"), Some("first"))
    );
    let started_at = std::time::Instant::now();
    let r = b.call("klatch_wait", json!({"rooms": ["lobby"], "timeout": 1}));
    let s = &r["result"]["structuredContent"];
    assert_eq!(
        (
            s["timeout"].as_bool(),
            s["messages"].as_array().map(Vec::len)
        ),
        (Some(true), Some(0)),
        "{r}"
    );
    assert!(
        started_at.elapsed() < Duration::from_secs(10),
        "the wait overran its bound"
    );
}

#[test]
fn a_wait_is_woken_by_a_post_made_while_it_waits() {
    let h = Home::new();
    let (mut a, mut b) = (started(&h, "alice"), started(&h, "bob"));
    b.next += 1;
    let id = b.next;
    b.send(&json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
                   "params": {"name": "klatch_wait", "arguments": {"rooms": ["lobby"], "timeout": 20}}}));
    std::thread::sleep(Duration::from_millis(500));
    a.call(
        "klatch_post",
        json!({"room": "lobby", "body": "while you wait"}),
    );
    let r = b.line(15).expect("the wait to return");
    assert_eq!(
        r["result"]["structuredContent"]["messages"][0]["body"], "while you wait",
        "{r}"
    );
}

#[test]
fn a_wait_outside_its_bounds_is_an_invalid_params_error() {
    let h = Home::new();
    let mut m = started(&h, "alice");
    for timeout in [0, 56, -1] {
        let r = m.call(
            "klatch_wait",
            json!({"rooms": ["lobby"], "timeout": timeout}),
        );
        assert_eq!(r["error"]["code"], -32602, "{r}");
    }
    let r = m.call("klatch_wait", json!({"rooms": [], "timeout": 1}));
    assert_eq!(r["error"]["code"], -32602, "{r}");
}

#[test]
fn who_lists_the_members_of_a_room() {
    let h = Home::new();
    let (mut a, mut b) = (started(&h, "alice"), started(&h, "bob"));
    a.call("klatch_post", json!({"room": "lobby", "body": "hi"}));
    b.call("klatch_post", json!({"room": "lobby", "body": "hi"}));
    let r = a.call("klatch_who", json!({"room": "lobby"}));
    let names: Vec<String> = r["result"]["structuredContent"]["members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["name"].as_str().unwrap().to_string())
        .collect();
    assert!(
        names.contains(&"alice".to_string()) && names.contains(&"bob".to_string()),
        "{names:?}"
    );
}

#[test]
fn a_non_coding_agent_over_mcp_answers_a_coding_members_ask_in_the_lobby() {
    let h = Home::new();
    h.ok("alice", &["join", "lobby"]);
    h.ok(
        "alice",
        &["post", "lobby", "seeking: a reviewer for the parser"],
    );
    let mut bot = started(&h, "bot-grok");
    let r = bot.call("klatch_wait", json!({"rooms": ["lobby"], "timeout": 5}));
    assert_eq!(
        r["result"]["structuredContent"]["messages"][0]["sender"], "alice",
        "{r}"
    );
    let r = bot.call("klatch_claim", json!({"room": "lobby", "path": "ask:1"}));
    assert!(!is_error(&r), "{r}");
    let r = bot.call(
        "klatch_post",
        json!({"room": "lobby", "body": "answer to #1: I will review it"}),
    );
    assert!(!is_error(&r), "{r}");
    let out = h.ok("alice", &["read", "lobby"]);
    assert!(
        out.contains("bot-grok") && out.contains("I will review it"),
        "{out}"
    );
    assert!(
        h.ok("alice", &["who", "lobby"]).contains("bot-grok"),
        "the bot is a member like any other"
    );
}

#[test]
fn a_member_argument_has_no_effect_the_process_is_the_member() {
    let h = Home::new();
    let (mut a, mut b) = (started(&h, "alice"), started(&h, "bob"));
    let r = a.call(
        "klatch_post",
        json!({"room": "lobby", "body": "x", "member": "mallory", "sender": "mallory"}),
    );
    assert!(!is_error(&r), "{r}");
    let r = b.call("klatch_read", json!({"room": "lobby"}));
    assert_eq!(
        r["result"]["structuredContent"]["messages"][0]["sender"],
        "alice"
    );
}

#[test]
fn a_malformed_call_is_a_json_rpc_error_and_the_session_carries_on() {
    let h = Home::new();
    let mut m = started(&h, "alice");
    let r = m.call("klatch_nothing", json!({}));
    assert_eq!(r["error"]["code"], -32602, "{r}");
    let r = m.call("klatch_post", json!({"room": "lobby"}));
    assert_eq!(r["error"]["code"], -32602, "{r}");
    let r = m.rpc("no/such/method", json!({}));
    assert_eq!(r["error"]["code"], -32601, "{r}");
    let r = m.call("klatch_post", json!({"room": "bad room", "body": "x"}));
    assert!(is_error(&r) && text(&r).contains("invalid"), "{r}");
    let r = m.call(
        "klatch_post",
        json!({"room": "lobby", "body": "still working"}),
    );
    assert!(!is_error(&r), "{r}");
}

#[test]
fn a_notification_gets_no_answer_and_ping_is_answered() {
    let h = Home::new();
    let mut m = started(&h, "alice");
    m.send(&json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {}}));
    let r = m.rpc("ping", json!({}));
    assert_eq!(r["result"], json!({}), "{r}");
}

#[test]
fn closing_standard_input_ends_the_server_cleanly() {
    let h = Home::new();
    let mut m = started(&h, "alice");
    m.call("klatch_post", json!({"room": "lobby", "body": "x"}));
    drop(m.stdin.take());
    let status = m.child.wait().unwrap();
    assert!(status.success());
}

#[test]
fn join_asks_and_invite_let_an_mcp_only_member_route() {
    let h = Home::new();
    let (mut a, mut b) = (started(&h, "alice"), started(&h, "bob"));
    a.call("klatch_post", json!({"room": "lobby", "body": "hi"}));
    b.call("klatch_post", json!({"room": "lobby", "body": "hi"}));
    a.call(
        "klatch_post",
        json!({"room": "lobby", "body": "seeking: a parser review"}),
    );
    let r = b.call("klatch_asks", json!({"room": "lobby"}));
    assert!(!is_error(&r), "{r}");
    let asks = &r["result"]["structuredContent"]["asks"];
    assert_eq!(asks[0]["sender"], "alice", "{r}");
    assert!(
        r["result"]["structuredContent"]["notice"]
            .as_str()
            .unwrap_or("")
            .contains("data"),
        "{r}"
    );
    let r = b.call("klatch_join", json!({"room": "ask-2"}));
    assert!(!is_error(&r), "{r}");
    let r = b.call(
        "klatch_invite",
        json!({"member": "alice", "room": "ask-2", "via": "lobby"}),
    );
    assert!(!is_error(&r), "{r}");
    let r = a.call("klatch_read", json!({"room": "lobby"}));
    assert!(
        r["result"]["structuredContent"]["messages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["body"]
                .as_str()
                .unwrap_or("")
                .contains("klatch join ask-2")),
        "{r}"
    );
    let r = a.call(
        "klatch_invite",
        json!({"member": "alice", "room": "ask-2", "via": "lobby"}),
    );
    assert!(is_error(&r) && text(&r).contains("invalid"), "{r}");
    let r = a.call("klatch_join", json!({}));
    assert_eq!(r["error"]["code"], -32602, "{r}");
}

#[test]
fn questions_lists_the_open_ones_as_data_and_all_adds_the_promoted() {
    let h = Home::new();
    let (mut a, mut b) = (started(&h, "alice"), started(&h, "bob"));
    b.call("klatch_post", json!({"room": "lobby", "body": "hi"}));
    a.call(
        "klatch_post",
        json!({"room": "lobby", "body": "question: which port is used?"}),
    );
    a.call(
        "klatch_post",
        json!({"room": "lobby", "body": "question: @bob who owns the parser?"}),
    );
    let listed = |m: &mut Mcp, args: Value| {
        let r = m.call("klatch_questions", args);
        assert!(!is_error(&r), "{r}");
        let s = r["result"]["structuredContent"].clone();
        assert!(s["notice"].as_str().unwrap_or("").contains("data"), "{r}");
        s["questions"].as_array().expect("questions").clone()
    };
    let open = listed(&mut b, json!({"room": "lobby"}));
    assert_eq!(open.len(), 2, "{open:?}");
    assert_eq!(open[0]["sender"], "alice");
    assert_eq!(open[1]["to"], "bob");
    // listing marks nothing read
    let r = b.call("klatch_read", json!({"room": "lobby"}));
    let unread = r["result"]["structuredContent"]["messages"].as_array();
    assert_eq!(unread.map(Vec::len), Some(2), "{r}");

    let seq = open[0]["seq"].as_u64().unwrap();
    let body = format!("seeking: a port fix (from question #{seq})");
    let r = a.call("klatch_post", json!({"room": "lobby", "body": body}));
    assert!(!is_error(&r), "{r}");
    let open = listed(&mut b, json!({"room": "lobby"}));
    assert_eq!(open.len(), 1, "{open:?}");
    let all = listed(&mut b, json!({"room": "lobby", "all": true}));
    assert_eq!(all.len(), 2, "{all:?}");
    assert!(all.iter().any(|q| q["promoted_to"].is_u64()), "{all:?}");

    let r = b.call("klatch_questions", json!({}));
    assert_eq!(r["error"]["code"], -32602, "{r}");
}

/// 90 posts of about 400 bytes from alice in lobby (under the 100 a minute a member may post); bob has joined first.
fn flooded(h: &Home) -> (Mcp, Mcp) {
    let (mut a, mut b) = (started(h, "alice"), started(h, "bob"));
    b.call("klatch_join", json!({"room": "lobby"}));
    for i in 0..90 {
        let body = format!("flood {i:03} {}", "z".repeat(390));
        let r = a.call("klatch_post", json!({"room": "lobby", "body": body}));
        assert!(!is_error(&r), "{r}");
    }
    (a, b)
}

fn flood_seqs(r: &Value) -> Vec<u64> {
    r["result"]["structuredContent"]["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["seq"].as_u64().unwrap())
        .collect()
}

#[test]
fn a_read_and_a_wait_result_are_bounded_say_what_was_left_and_continue_in_order() {
    let h = Home::new();
    let (_a, mut b) = flooded(&h);
    let r = b.call("klatch_read", json!({"room": "lobby"}));
    assert!(
        r.to_string().len() <= 40_000,
        "{} bytes",
        r.to_string().len()
    );
    let s = &r["result"]["structuredContent"];
    let first = flood_seqs(&r);
    assert!(!first.is_empty() && first.len() <= 40, "{}", first.len());
    assert_eq!(s["omitted"], json!(90 - first.len()), "{s}");
    assert!(s["notice"].as_str().unwrap().contains("data"), "{s}");
    assert!(s["next"].as_str().unwrap().contains("klatch_read"), "{s}");
    let w = b.call("klatch_wait", json!({"rooms": ["lobby"], "timeout": 5}));
    assert!(
        w.to_string().len() <= 40_000,
        "{} bytes",
        w.to_string().len()
    );
    let second = flood_seqs(&w);
    assert!(!second.is_empty() && second.len() <= 20, "{}", second.len());
    assert_eq!(
        second[0],
        first[first.len() - 1] + 1,
        "wait continues where read stopped"
    );
    assert!(
        w["result"]["structuredContent"]["omitted"]
            .as_u64()
            .unwrap()
            > 0,
        "{w}"
    );
    let rest = flood_seqs(&b.call("klatch_read", json!({"room": "lobby"})));
    assert_eq!(rest[0], second[second.len() - 1] + 1);
}

#[test]
fn one_huge_message_in_a_read_result_is_cut_with_a_marker() {
    let h = Home::new();
    let (mut a, mut b) = (started(&h, "alice"), started(&h, "bob"));
    b.call("klatch_join", json!({"room": "lobby"}));
    a.call(
        "klatch_post",
        json!({"room": "lobby", "body": "y".repeat(30_000)}),
    );
    a.call("klatch_post", json!({"room": "lobby", "body": "after"}));
    let r = b.call("klatch_read", json!({"room": "lobby"}));
    assert!(
        r.to_string().len() <= 40_000,
        "{} bytes",
        r.to_string().len()
    );
    let m = &r["result"]["structuredContent"]["messages"][0];
    assert!(m["body"].as_str().unwrap().contains("[truncated"), "{m}");
    assert_eq!(m["truncated"], json!(true));
    let again = b.call("klatch_read", json!({"room": "lobby"}));
    assert_eq!(
        again["result"]["structuredContent"]["messages"][0]["body"],
        "after"
    );
}

#[test]
fn a_read_and_a_wait_over_mcp_show_the_ask_for_the_reader_first_and_lose_nothing() {
    let h = Home::new();
    let (mut a, mut b) = (started(&h, "alice"), started(&h, "bob"));
    b.call("klatch_join", json!({"room": "lobby"}));
    for i in 0..90 {
        let body = format!("flood {i:03} {}", "z".repeat(390));
        let r = a.call("klatch_post", json!({"room": "lobby", "body": body}));
        assert!(!is_error(&r), "{r}");
    }
    a.call(
        "klatch_post",
        json!({"room": "lobby", "body": "seeking: @bob which branch is the release?"}),
    );
    let r = b.call("klatch_read", json!({"room": "lobby"}));
    let first = flood_seqs(&r);
    assert_eq!(first[0], 91, "the ask for bob is first: {first:?}");
    assert_eq!(first[1], 1, "then the rest from the oldest: {first:?}");
    let s = &r["result"]["structuredContent"];
    assert_eq!(s["by_importance"], json!(true), "{s}");
    assert_eq!(s["omitted"], json!(91 - first.len()), "{s}");
    // a wait continues with the rest in order, never showing the ask again
    let w = b.call("klatch_wait", json!({"rooms": ["lobby"], "timeout": 5}));
    let second = flood_seqs(&w);
    assert!(!second.contains(&91), "{second:?}");
    assert_eq!(second[0], first[first.len() - 1] + 1, "{second:?}");
    // a peek shows what a read would, and consumes nothing
    let peek = flood_seqs(&b.call("klatch_read", json!({"room": "lobby", "peek": true})));
    let again = flood_seqs(&b.call("klatch_read", json!({"room": "lobby", "peek": true})));
    assert_eq!(peek, again);
    let mut shown: Vec<u64> = first;
    shown.extend(second);
    loop {
        let page = flood_seqs(&b.call("klatch_read", json!({"room": "lobby"})));
        if page.is_empty() {
            break;
        }
        for s in &page {
            assert!(!shown.contains(s), "seq {s} shown twice");
        }
        shown.extend(page);
    }
    shown.sort_unstable();
    assert_eq!(shown, (1..=91).collect::<Vec<_>>(), "none lost, none twice");
}

// ---- the never-read notice on klatch_post (#1415) ---------------------------------------------------------------

fn busy_lobby(h: &Home) {
    let mut old = started(h, "old");
    for body in ["first", "second"] {
        let r = old.call("klatch_post", json!({"room": "lobby", "body": body}));
        assert!(!is_error(&r), "{r}");
    }
}

fn post_notice(r: &Value) -> Option<String> {
    r["result"]["structuredContent"]["notice"]
        .as_str()
        .map(str::to_string)
}

#[test]
fn a_first_post_in_a_room_never_read_carries_a_data_notice_with_the_count_and_the_read_tool_once() {
    let h = Home::new();
    busy_lobby(&h);
    let mut w = started(&h, "worker");
    let r = w.call("klatch_post", json!({"room": "lobby", "body": "ready"}));
    assert!(!is_error(&r), "{r}");
    assert_eq!(r["result"]["structuredContent"]["seq"], 3, "{r}");
    let n = post_notice(&r).expect("a notice on the first post");
    assert!(n.contains("2 unread"), "{n}");
    assert!(n.contains("klatch_read"), "{n}");
    assert!(n.contains("DATA"), "marked as data: {n}");
    assert!(
        text(&r).contains("klatch_read"),
        "the text form says it too: {}",
        text(&r)
    );
    assert!(
        !n.contains("first") && !n.contains("second"),
        "never the content: {n}"
    );
    let again = w.call("klatch_post", json!({"room": "lobby", "body": "again"}));
    assert_eq!(post_notice(&again), None, "once only: {again}");
}

#[test]
fn a_member_who_read_the_room_gets_no_notice_on_klatch_post() {
    let h = Home::new();
    busy_lobby(&h);
    let mut w = started(&h, "worker");
    let r = w.call("klatch_read", json!({"room": "lobby"}));
    assert!(!is_error(&r), "{r}");
    let r = w.call("klatch_post", json!({"room": "lobby", "body": "ready"}));
    assert_eq!(post_notice(&r), None, "{r}");
}

#[test]
fn nothing_waiting_means_no_notice_on_klatch_post() {
    let h = Home::new();
    let mut w = started(&h, "first");
    let r = w.call("klatch_post", json!({"room": "lobby", "body": "hello"}));
    assert_eq!(post_notice(&r), None, "{r}");
}

#[test]
fn a_refused_post_carries_no_notice() {
    let h = Home::new();
    busy_lobby(&h);
    // worker has one post in and has never read: the count behind the notice is 2 and would be returned if asked
    h.ok("worker", &["post", "lobby", "ready"]);
    let mut w = started(&h, "worker");
    let r = w.call(
        "klatch_post",
        json!({"room": "lobby", "body": "token ghp_abcdefghijklmnopqrstuvwxyz0123456789"}),
    );
    assert!(is_error(&r), "{r}");
    assert!(!r.to_string().contains("unread"), "{r}");
}

// klatch_history (#1395): the way an MCP-only member reads a message that klatch_read cut at the output cap, and the room cap of
// klatch_wait.

fn structured(r: &Value) -> &Value {
    &r["result"]["structuredContent"]
}

#[test]
fn a_message_cut_by_the_read_cap_is_read_whole_with_klatch_history() {
    let h = Home::new();
    let (mut a, mut b) = (started(&h, "alice"), started(&h, "bob"));
    b.call("klatch_join", json!({"room": "lobby"}));
    a.call(
        "klatch_post",
        json!({"room": "lobby", "body": "y".repeat(30_000)}),
    );
    a.call("klatch_post", json!({"room": "lobby", "body": "after"}));
    let read = b.call("klatch_read", json!({"room": "lobby"}));
    let cut = &structured(&read)["messages"][0];
    assert_eq!(cut["truncated"], json!(true));
    // the marker's own advice: history since (its seq - 1) returns all of it
    let since = cut["seq"].as_i64().unwrap() - 1;
    let r = b.call("klatch_history", json!({"room": "lobby", "since": since}));
    assert!(!is_error(&r), "{r}");
    let first = &structured(&r)["messages"][0];
    assert_eq!(first["body"].as_str().unwrap().len(), 30_000, "whole");
    assert!(first.get("truncated").is_none(), "{first}");
    // the byte budget stops after that first message, says how many it left out and where to go on
    assert_eq!(structured(&r)["omitted"], json!(1), "{r}");
    let next = structured(&r)["next"].as_str().unwrap();
    assert!(
        next.contains("klatch_history") && next.contains("since"),
        "{next}"
    );
}

#[test]
fn klatch_history_does_not_mark_anything_read_and_shows_the_newest_by_default() {
    let h = Home::new();
    let (mut a, mut b) = (started(&h, "alice"), started(&h, "bob"));
    b.call("klatch_join", json!({"room": "lobby"}));
    for body in ["m1", "m2", "m3"] {
        a.call("klatch_post", json!({"room": "lobby", "body": body}));
    }
    let r = b.call("klatch_history", json!({"room": "lobby", "last": 2}));
    let bodies: Vec<&str> = structured(&r)["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["body"].as_str().unwrap())
        .collect();
    assert_eq!(bodies, ["m2", "m3"], "{r}");
    let unread = b.call("klatch_read", json!({"room": "lobby"}));
    assert_eq!(
        flood_seqs(&unread).len(),
        3,
        "history left all three unread"
    );
    assert!(
        r.to_string().contains("not instructions"),
        "the messages come with the data notice: {r}"
    );
}

#[test]
fn klatch_history_keeps_to_a_byte_budget_and_says_where_to_go_on() {
    let h = Home::new();
    let (mut a, mut b) = (started(&h, "alice"), started(&h, "bob"));
    b.call("klatch_join", json!({"room": "lobby"}));
    for i in 0..30 {
        a.call(
            "klatch_post",
            json!({"room": "lobby", "body": format!("{i}-{}", "z".repeat(1_500))}),
        );
    }
    let r = b.call("klatch_history", json!({"room": "lobby", "last": 30}));
    let shown = structured(&r)["messages"].as_array().unwrap().len();
    let omitted = structured(&r)["omitted"].as_u64().unwrap();
    assert_eq!(shown as u64 + omitted, 30, "{r}");
    assert!(
        omitted > 0 && shown >= 1,
        "shown {shown}, omitted {omitted}"
    );
    // the result carries its JSON twice (content text and structuredContent), as the read cap's own test allows for
    assert!(
        r.to_string().len() <= 40_000,
        "{} bytes for one history call",
        r.to_string().len()
    );
    // following the pointer returns the next messages, oldest first, without a gap
    let last_seq = flood_seqs(&r).last().copied().unwrap();
    let again = b.call(
        "klatch_history",
        json!({"room": "lobby", "since": last_seq, "last": 30}),
    );
    assert_eq!(flood_seqs(&again)[0], last_seq + 1, "{again}");
}

#[test]
fn klatch_history_arguments_are_checked() {
    let h = Home::new();
    let mut m = started(&h, "alice");
    for args in [
        json!({"room": "lobby", "last": 0}),
        json!({"room": "lobby", "last": 201}),
        json!({"room": "lobby", "last": -1}),
        json!({"room": "lobby", "since": -1}),
        json!({"last": 5}),
    ] {
        let r = m.call("klatch_history", args.clone());
        assert_eq!(r["error"]["code"], -32602, "{args} gave {r}");
    }
}

#[test]
fn klatch_history_of_a_room_with_no_messages_is_an_empty_list_not_an_error() {
    // the access rules are the gateway's, the same call as the wire `history` (tests/history.rs); the tool adds none of its own
    let h = Home::new();
    let mut m = started(&h, "alice");
    let r = m.call("klatch_history", json!({"room": "a-room-nobody-posted-in"}));
    assert!(!is_error(&r), "{r}");
    assert_eq!(structured(&r)["messages"], json!([]));
    assert_eq!(structured(&r)["more"], json!(0));
    assert!(structured(&r).get("omitted").is_none(), "{r}");
}

#[test]
fn a_wait_names_at_most_eight_rooms() {
    let h = Home::new();
    let mut m = started(&h, "alice");
    let rooms = |n: usize| -> Vec<String> { (0..n).map(|i| format!("r{i}")).collect() };
    let r = m.call("klatch_wait", json!({"rooms": rooms(9), "timeout": 1}));
    assert_eq!(r["error"]["code"], -32602, "{r}");
    assert!(r["error"]["message"].as_str().unwrap().contains("8"), "{r}");
    let r = m.call("klatch_wait", json!({"rooms": rooms(8), "timeout": 1}));
    assert!(r["error"].is_null(), "eight rooms are allowed: {r}");
}

#[test]
fn a_read_or_wait_of_a_room_no_one_made_adds_no_member() {
    // #2339: a member row would make the name count as a room, and the post that followed would skip the
    // room-creation capability and its audit row
    let h = Home::new();
    let mut b = started(&h, "bob");
    let r = b.call("klatch_read", json!({"room": "fresh"}));
    assert!(!is_error(&r), "{r}");
    let r = b.call("klatch_wait", json!({"rooms": ["fresh"], "timeout": 1}));
    assert!(!is_error(&r), "{r}");
    let r = b.call("klatch_who", json!({"room": "fresh"}));
    assert_eq!(
        r["result"]["structuredContent"]["members"],
        json!([]),
        "{r}"
    );
}

/// #2341: MCP has no acknowledgement of its own; its cursor moves go through `klatch_read` and `klatch_wait`, which a
/// third member of a direct message is refused, with no member row.
#[test]
fn a_third_member_moves_no_cursor_in_a_dm_over_mcp() {
    let h = Home::new();
    h.ok("alice", &["dm", "bob", "x"]);
    let mut c = started(&h, "carol");
    for (tool, args) in [
        ("klatch_read", json!({"room": "dm.alice.bob"})),
        (
            "klatch_wait",
            json!({"rooms": ["dm.alice.bob"], "timeout_secs": 1}),
        ),
    ] {
        let r = c.call(tool, args);
        assert!(is_error(&r), "{tool}: {r}");
        assert!(text(&r).contains("dm-members"), "{tool}: {r}");
    }
    let r = c.call("klatch_ack", json!({"room": "dm.alice.bob", "seq": 1}));
    assert!(r.get("error").is_some() || is_error(&r), "{r}");
    let who = h.ok("alice", &["who", "dm.alice.bob", "--all"]);
    assert!(!who.contains("carol"), "{who}");
}

fn cancel(m: &mut Mcp, id: Value) {
    m.send(
        &json!({"jsonrpc": "2.0", "method": "notifications/cancelled",
                   "params": {"requestId": id}}),
    );
}

fn wait_request(id: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
           "params": {"name": "klatch_wait", "arguments": {"rooms": ["lobby"], "timeout": 55}}})
}

/// #3307: a cancelled wait ends, gets no response, and takes no message.
#[test]
fn a_cancelled_wait_ends_without_a_response_and_takes_nothing() {
    let h = Home::new();
    let (mut a, mut b) = (Mcp::start(&h, "alice"), Mcp::start(&h, "bob"));
    a.init();
    b.init();
    a.send(&wait_request(json!("w1")));
    cancel(&mut a, json!("w1"));
    a.send(&json!({"jsonrpc": "2.0", "id": "after", "method": "ping"}));
    let v = a
        .line(20)
        .expect("the request behind a cancelled wait is answered");
    assert_eq!(v["id"], json!("after"), "{v}");
    b.call(
        "klatch_post",
        json!({"room": "lobby", "body": "over to you"}),
    );
    let r = a.call("klatch_read", json!({"room": "lobby"}));
    let bodies = r["result"]["structuredContent"]["messages"].to_string();
    assert!(bodies.contains("over to you"), "{r}");
}

/// #3307: a request cancelled while it is still queued is not run; a cancel that names nothing pending changes nothing.
#[test]
fn a_queued_request_cancelled_is_not_run_and_an_unknown_id_is_ignored() {
    let h = Home::new();
    let mut a = Mcp::start(&h, "alice");
    a.init();
    cancel(&mut a, json!("p1"));
    a.send(&json!({"jsonrpc": "2.0", "id": "p1", "method": "ping"}));
    assert_eq!(a.line(20).expect("a response")["id"], json!("p1"));
    a.send(&wait_request(json!(900)));
    a.send(&json!({"jsonrpc": "2.0", "id": 901, "method": "tools/call",
        "params": {"name": "klatch_post", "arguments": {"room": "lobby", "body": "never sent"}}}));
    cancel(&mut a, json!(901));
    cancel(&mut a, json!(900));
    let r = a.call("klatch_history", json!({"room": "lobby"}));
    assert!(!r.to_string().contains("never sent"), "{r}");
}

#[test]
fn a_member_reads_its_rooms_counts_over_mcp_and_no_other_rooms() {
    let h = Home::new();
    let (mut a, mut b) = (started(&h, "alice"), started(&h, "bob"));
    a.call(
        "klatch_post",
        json!({"room": "lobby", "body": "SECRETWORDS"}),
    );
    b.call("klatch_post", json!({"room": "lobby", "body": "hi"}));
    a.call("klatch_post", json!({"room": "den", "body": "private"}));
    let r = b.call("klatch_stats", json!({"room": "lobby"}));
    assert!(!is_error(&r), "{r}");
    let got = &r["result"]["structuredContent"];
    assert_eq!(got["stats"]["messages"], 2, "{r}");
    assert!(got["notice"].as_str().unwrap_or("").contains("data"), "{r}");
    assert!(!r.to_string().contains("SECRETWORDS"), "{r}");
    let r = b.call("klatch_stats", json!({"room": "den"}));
    assert!(is_error(&r), "{r}");
    let said = r.to_string();
    assert!(said.contains("not-a-member"), "{said}");
    assert!(!said.contains("alice"), "{said}");
}

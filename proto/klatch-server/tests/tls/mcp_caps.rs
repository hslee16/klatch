//! What one credential can hold on `POST /mcp` (#2397, the guard of the stream and WebSocket routes, #1517, #112): a
//! `klatch_wait` keeps its connection for up to 55 seconds, so the route counts a member's exchanges in flight and refuses
//! the one over `--mcp-max-per-member` (default 4) with the `503 busy` a full server gives anyone. The server runs against
//! a temporary store on loopback; every read has a timeout.
//!
//! A client cannot tell from the connection whether the server has counted its exchange yet: silence is also what a server
//! that has not read the request gives. So the servers here are asked to write a line for each place taken, and a test
//! that goes on to meet the cap waits for that line (#2572).

use crate::tls_common;

use std::io::{Read, Write};
use std::time::{Duration, Instant};
use tls_common::wire::*;
use tls_common::ws::*;
use tls_common::*;

const SLACK: Duration = Duration::from_secs(10);
const PING: &str = r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;
const NAMES: [&str; 2] = ["alice", "bob"];
/// Ask the server to say when it takes a place, and what it then writes.
const SAY: [(&str, &str); 1] = [("KLATCH_TEST_MCP_PLACE_LINE", "1")];
const TAKEN: &str = "klatch-server: test: mcp place taken\n";

fn wait_call(timeout: u32) -> String {
    serde_json::json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{
        "name":"klatch_wait","arguments":{"rooms":["lobby"],"timeout":timeout}}})
    .to_string()
}

/// The head of a `POST /mcp` of `body` (the body is not part of it).
fn mcp_head(member: &str, token: &str, extra: &str, length: usize) -> String {
    format!(
        "POST /mcp HTTP/1.1\r\nHost: localhost\r\nX-Klatch-Member: {member}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\n{extra}Content-Length: {length}\r\n\r\n"
    )
}

/// Send `text` on a new connection and hand the connection back open.
fn send(net: &Net, text: &str) -> Conn {
    let mut c = net.connect();
    c.set_read_timeout(Duration::from_secs(5));
    c.write_all(text.as_bytes()).unwrap();
    c.flush().unwrap();
    c
}

/// What arrives on `c` until it ends or `limit` passes.
fn read_for(c: &mut Conn, limit: Duration) -> String {
    c.set_read_timeout(Duration::from_millis(300));
    let until = Instant::now() + limit;
    let mut out = Vec::new();
    let mut buf = [0u8; 512];
    while Instant::now() < until {
        match c.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => out.extend_from_slice(&buf[..n]),
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(_) => break,
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The whole answer to one exchange of `body`.
fn answer(net: &Net, member: &str, token: &str, body: &str) -> String {
    let mut c = send(net, &(mcp_head(member, token, "", body.len()) + body));
    read_for(&mut c, Duration::from_secs(5))
}

fn status(text: &str) -> u16 {
    text.split(' ')
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0)
}

fn ping(net: &Net, who: usize, tokens: &[String]) -> u16 {
    status(&answer(net, NAMES[who], &tokens[who], PING))
}

/// Ping until the server lets it in (a place given back is seen a moment after the client lets go).
fn pings_soon(net: &Net, who: usize, tokens: &[String]) -> bool {
    let until = Instant::now() + SLACK;
    while Instant::now() < until {
        if ping(net, who, tokens) == 200 {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

/// Send `text`, an exchange that does not end by itself, and return once the server has taken a place for it. Only for
/// a server whose other exchanges are all answered, so the new line is this one's.
fn held(net: &Net, dir: &Dir, text: &str) -> Conn {
    let before = dir.log().matches(TAKEN).count();
    let c = send(net, text);
    let until = Instant::now() + SLACK;
    while dir.log().matches(TAKEN).count() == before {
        assert!(Instant::now() < until, "no place taken:\n{}", dir.log());
        std::thread::sleep(Duration::from_millis(10));
    }
    c
}

/// A `klatch_wait` of the longest bound that the server has taken: nothing is answered while it waits.
fn held_wait(net: &Net, dir: &Dir, member: &str, token: &str) -> Conn {
    let body = wait_call(55);
    let mut c = held(net, dir, &(mcp_head(member, token, "", body.len()) + &body));
    let early = read_for(&mut c, Duration::from_millis(600));
    assert!(early.is_empty(), "the wait was answered at once: {early:?}");
    c
}

#[test]
fn a_member_cannot_fill_the_listener_with_waits_and_the_refusal_names_nobody() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    // six slots, the default cap per member of four
    let rig = plain_server_env(&["--max-connections", "6"], &SAY);
    let held: Vec<Conn> = (0..4)
        .map(|_| held_wait(&rig.net, &rig.dir, "alice", &rig.tokens[0]))
        .collect();
    let refused = answer(&rig.net, "alice", &rig.tokens[0], &wait_call(55));
    assert_eq!(status(&refused), 503, "alice's fifth wait: {refused:?}");
    // bob is served while alice holds all she may
    assert_eq!(ping(&rig.net, 1, &rig.tokens), 200);
    // the very bytes a full server gives anyone
    let full = plain_server(&["--max-connections", "1"]);
    let _holder = Sse::open(&full.net, "bob", &full.tokens[1]);
    let when_full = answer(&full.net, "alice", &full.tokens[0], PING);
    assert_eq!(refused, when_full);
    drop(held);
}

#[test]
fn a_place_comes_back_with_the_end_of_the_exchange() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let rig = plain_server_env(&["--mcp-max-per-member", "1"], &SAY);
    // one after another never meets the cap: the place is given back before the answer is sent
    for round in 0..8 {
        assert_eq!(ping(&rig.net, 0, &rig.tokens), 200, "round {round}");
    }
    // a wait that times out by itself
    let short = answer(&rig.net, "alice", &rig.tokens[0], &wait_call(1));
    assert_eq!(status(&short), 200, "{short:?}");
    assert_eq!(ping(&rig.net, 0, &rig.tokens), 200);
    // a wait whose client leaves
    let wait = held_wait(&rig.net, &rig.dir, "alice", &rig.tokens[0]);
    assert_eq!(ping(&rig.net, 0, &rig.tokens), 503);
    drop(wait);
    assert!(pings_soon(&rig.net, 0, &rig.tokens), "place not given back");
}

#[test]
fn only_the_proven_member_is_counted_and_a_refused_request_keeps_no_place() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let rig = plain_server_env(&["--mcp-max-per-member", "1"], &SAY);
    // no proof, no place: bob's token under alice's name and the reverse
    for _ in 0..3 {
        assert_eq!(
            status(&answer(&rig.net, "alice", &rig.tokens[1], PING)),
            401
        );
        assert_eq!(status(&answer(&rig.net, "bob", &rig.tokens[0], PING)), 401);
    }
    // refusals after the credential: a bad Accept, a body that is not JSON
    let mut c = send(
        &rig.net,
        &(mcp_head("alice", &rig.tokens[0], "Accept: text/html\r\n", PING.len()) + PING),
    );
    assert_eq!(status(&read_for(&mut c, Duration::from_secs(5))), 406);
    assert_eq!(status(&answer(&rig.net, "alice", &rig.tokens[0], "{")), 400);
    assert_eq!(ping(&rig.net, 0, &rig.tokens), 200);
    // alice at her cap is refused whatever a forwarded header says, and bob has a place of his own
    let held = held_wait(&rig.net, &rig.dir, "alice", &rig.tokens[0]);
    let mut forged = send(
        &rig.net,
        &(mcp_head(
            "alice",
            &rig.tokens[0],
            "X-Forwarded-User: bob\r\n",
            PING.len(),
        ) + PING),
    );
    assert_eq!(status(&read_for(&mut forged, Duration::from_secs(5))), 503);
    assert_eq!(ping(&rig.net, 1, &rig.tokens), 200);
    drop(held);
}

#[test]
fn a_body_still_being_sent_holds_the_place() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let rig = plain_server_env(&["--mcp-max-per-member", "1"], &SAY);
    let head = mcp_head("alice", &rig.tokens[0], "", PING.len());
    let mut slow = held(&rig.net, &rig.dir, &head);
    let early = read_for(&mut slow, Duration::from_millis(600));
    assert!(early.is_empty(), "{early:?}");
    assert_eq!(ping(&rig.net, 0, &rig.tokens), 503);
    slow.write_all(PING.as_bytes()).unwrap();
    slow.flush().unwrap();
    assert_eq!(status(&read_for(&mut slow, Duration::from_secs(5))), 200);
    assert!(pings_soon(&rig.net, 0, &rig.tokens));
}

#[test]
fn mcp_and_the_event_streams_are_counted_apart() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let rig = plain_server_env(
        &["--mcp-max-per-member", "1", "--stream-max-per-member", "1"],
        &SAY,
    );
    let _stream = Sse::open(&rig.net, "alice", &rig.tokens[0]);
    let _wait = held_wait(&rig.net, &rig.dir, "alice", &rig.tokens[0]);
}

#[cfg(feature = "remote-listeners")]
#[test]
fn over_tls_the_cap_holds_too() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let rig = tls_server_env(&["--mcp-max-per-member", "1"], &SAY);
    let wait = held_wait(&rig.net, &rig.dir, "alice", &rig.tokens[0]);
    assert_eq!(ping(&rig.net, 0, &rig.tokens), 503);
    assert_eq!(ping(&rig.net, 1, &rig.tokens), 200);
    drop(wait);
    assert!(pings_soon(&rig.net, 0, &rig.tokens), "place not given back");
}

#[test]
fn the_flag_has_the_bounds_of_the_other_caps_per_member() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let cases: [&[&str]; 5] = [
        &["--mcp-max-per-member", "0"],
        &["--mcp-max-per-member", "x"],
        &["--mcp-max-per-member", "33"],
        &["--mcp-max-per-member", "4", "--max-connections", "3"],
        &["--max-connections", "3", "--mcp-max-per-member", "4"],
    ];
    for case in cases {
        let dir = Dir::new();
        let mut args: Vec<String> = vec!["--listen".into(), "127.0.0.1:0".into()];
        args.extend(case.iter().map(|s| s.to_string()));
        let (code, log) = refused_start(&dir, "http", &args);
        assert_eq!(code, Some(1), "{case:?}: {log}");
        assert!(
            log.contains("--mcp-max-per-member") && log.contains("--max-connections"),
            "{case:?}: {log}"
        );
    }
}

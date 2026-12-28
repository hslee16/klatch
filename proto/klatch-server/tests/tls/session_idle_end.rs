//! An idle session whose credential ended is ended by the server on its tick (#2502), with nothing asked and nothing
//! polled: the connection closes and its per-member slot is free again. Before this the slot stayed taken until the
//! connection's age limit (a daemon connection has none). A throwaway store and server per test.

use crate::tls_common;

use serde_json::Value;
#[cfg(feature = "remote-listeners")]
use serde_json::json;
use std::time::{Duration, Instant};
use tls_common::wire::*;
use tls_common::ws::*;

#[cfg(feature = "remote-listeners")]
fn texts(frames: &[Frame]) -> Vec<Value> {
    frames
        .iter()
        .filter_map(|f| match f {
            Frame::Text(t) => serde_json::from_str(t).ok(),
            _ => None,
        })
        .collect()
}

#[cfg(feature = "remote-listeners")]
/// The status the server answers an upgrade with, the connection let go at once.
fn upgrade_status(net: &Net, member: &str, token: &str) -> u16 {
    let creds = credential(member, token);
    let extra: Vec<(&str, &str)> = creds
        .iter()
        .map(|(n, v)| (n.as_str(), v.as_str()))
        .collect();
    net.ws_upgrade(&extra).0
}

fn says_credential_ended(frame: &Value) -> bool {
    frame["type"] == "refusal" && frame["rule"] == "credential" && frame["request"].is_null()
}

#[cfg(feature = "remote-listeners")]
#[test]
fn an_idle_websocket_is_closed_on_a_revoke_and_its_slot_is_free() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let rig = plain_server(&["--ws-max-per-member", "1"]);
    let mut old = rig.net.ws_open("alice", &rig.tokens[0]);
    old.recv().unwrap();

    // the one slot is taken, as the cap says
    assert_eq!(upgrade_status(&rig.net, "alice", &rig.tokens[0]), 503);

    revoke_credential(&rig.dir, "alice");
    let new_token = issue_credential(&rig.dir, "alice");

    // nothing is sent and nothing is asked: the server ends the session by itself
    let started = Instant::now();
    let frames = old.until_end();
    assert!(
        texts(&frames).iter().any(says_credential_ended),
        "{frames:?}"
    );
    assert!(
        frames
            .iter()
            .any(|f| matches!(f, Frame::Close(Some(1008), _))),
        "{frames:?}"
    );
    assert!(started.elapsed() < Duration::from_secs(10));

    // whoever holds the new credential gets the slot (the old socket's thread frees it a moment after it closed)
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        let status = upgrade_status(&rig.net, "alice", &new_token);
        if status == 101 {
            break;
        }
        assert_eq!(status, 503);
        assert!(Instant::now() < until, "the slot was never freed");
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(feature = "remote-listeners")]
#[test]
fn an_idle_websocket_whose_credential_is_still_valid_is_not_closed() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let rig = plain_server(&[]);
    let mut ws = rig.net.ws_open("alice", &rig.tokens[0]);
    ws.recv().unwrap();
    // at least three of the server's looks go by (one a second); a request now and then keeps the idle limit of the
    // test server off, and leaves ticks with nothing to do between
    for _ in 0..6 {
        std::thread::sleep(Duration::from_millis(700));
        let said = ws.request("join", json!({"room": "still"}));
        assert_eq!(said["ok"], true, "{said}");
    }
}

#[test]
fn an_idle_event_stream_ends_on_a_revoke_and_its_slot_is_free() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let rig = plain_server(&["--stream-max-per-member", "1"]);
    let mut old = Sse::open(&rig.net, "alice", &rig.tokens[0]);
    assert_eq!(old.recv().unwrap()["attribution"], "verified");

    let bearer = format!("Bearer {}", rig.tokens[0]);
    let full = status_of(
        &rig.net,
        ("GET", "/v1/stream"),
        &[("X-Klatch-Member", "alice"), ("Authorization", &bearer)],
        b"",
    );
    assert_eq!(full, 503);

    revoke_credential(&rig.dir, "alice");
    let new_token = issue_credential(&rig.dir, "alice");

    let mut said = Vec::new();
    while let Some(f) = old.recv() {
        said.push(f);
    }
    assert!(said.iter().any(says_credential_ended), "{said:?}");

    let until = Instant::now() + Duration::from_secs(10);
    loop {
        let bearer = format!("Bearer {new_token}");
        let status = status_of(
            &rig.net,
            ("GET", "/v1/stream"),
            &[("X-Klatch-Member", "alice"), ("Authorization", &bearer)],
            b"",
        );
        if status == 200 {
            break;
        }
        assert_eq!(status, 503);
        assert!(Instant::now() < until, "the slot was never freed");
        std::thread::sleep(Duration::from_millis(100));
    }
}

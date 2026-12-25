//! An open session and a reissue of its member's credential (#2344): a WebSocket or an event stream proved one token when
//! it was opened. After that credential is revoked and another is issued under the same name, with the session idle all
//! the while, the old session must neither act nor receive. A throwaway store and server per test.

use crate::tls_common;

#[cfg(feature = "remote-listeners")]
use serde_json::Value;
use serde_json::json;
use tls_common::wire::*;
use tls_common::ws::*;

/// Revoke alice's credential and issue her another; the new token.
fn replace_alice(rig: &PlainRig) -> String {
    revoke_credential(&rig.dir, "alice");
    issue_credential(&rig.dir, "alice")
}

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
#[test]
fn an_idle_unsubscribed_websocket_is_refused_and_closed_after_a_revoke_and_reissue() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let rig = plain_server(&[]);
    let mut old = rig.net.ws_open("alice", &rig.tokens[0]);
    old.recv().unwrap();
    assert_eq!(old.request("join", json!({"room": "rev"}))["ok"], true);

    let new_token = replace_alice(&rig);

    // the server may end the idle socket on its own tick before this is read (#2502); either way it is refused and closed
    old.text_if_open(&json!({"v":1,"type":"request","id":"after","method":"post","params":{"room":"rev","body":"from the old socket"}}).to_string());
    let frames = old.until_end();
    let said = texts(&frames);
    assert!(
        said.iter()
            .any(|f| f["type"] == "refusal" && f["rule"] == "credential"),
        "{frames:?}"
    );
    assert!(!said.iter().any(|f| f["ok"] == true), "{frames:?}");
    assert!(
        frames
            .iter()
            .any(|f| matches!(f, Frame::Close(Some(1008), _))),
        "{frames:?}"
    );

    // the new credential works and finds nothing the old socket wrote
    let mut new = rig.net.ws_open("alice", &new_token);
    new.recv().unwrap();
    let history = new.request("history", json!({"room": "rev", "last": 5}));
    assert_eq!(history["ok"], true, "{history}");
    assert!(!history.to_string().contains("from the old socket"));
}

#[cfg(feature = "remote-listeners")]
#[test]
fn a_subscribed_websocket_receives_nothing_posted_after_a_revoke_and_reissue() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let rig = plain_server(&[]);
    let mut old = rig.net.ws_open("alice", &rig.tokens[0]);
    let mut bob = rig.net.ws_open("bob", &rig.tokens[1]);
    old.recv().unwrap();
    bob.recv().unwrap();
    for c in [&mut old, &mut bob] {
        assert_eq!(c.request("join", json!({"room": "rev"}))["ok"], true);
    }
    assert_eq!(
        old.request("subscribe", json!({"room": "rev", "from_seq": 0}))["ok"],
        true
    );

    replace_alice(&rig);
    bob.post("rev", "after the reissue");

    let frames = old.until_end();
    let said = format!("{:?}", texts(&frames));
    assert!(!said.contains("after the reissue"), "{said}");
}

#[test]
fn an_event_stream_is_refused_and_receives_nothing_after_a_revoke_and_reissue() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let rig = plain_server(&[]);
    let mut old = Sse::open(&rig.net, "alice", &rig.tokens[0]);
    assert_eq!(old.recv().unwrap()["attribution"], "verified");
    assert_eq!(old.request("join", json!({"room": "rev"}))["ok"], true);

    let new_token = replace_alice(&rig);

    // the old token opens and posts nothing any more
    let answer = status_of(
        &rig.net,
        ("GET", "/v1/stream"),
        &[
            ("X-Klatch-Member", "alice"),
            ("Authorization", &format!("Bearer {}", rig.tokens[0])),
        ],
        b"",
    );
    assert_eq!(answer, 401);
    // whoever holds the new one cannot drive the old session either: it stays the session of the old token
    let bearer = format!("Bearer {new_token}");
    let session = old.session.clone();
    let frame = json!({"v":1,"type":"request","id":"x1","method":"post","params":{"room":"rev","body":"into the old stream"}});
    let status = status_of(
        &rig.net,
        ("POST", "/v1/frames"),
        &[
            ("X-Klatch-Member", "alice"),
            ("Authorization", &bearer),
            ("X-Klatch-Session", &session),
        ],
        format!("{frame}\n").as_bytes(),
    );
    // the server may already have ended the idle old session on its tick (#2502): then there is no session to drive (404);
    // if it has not yet, the post is taken and the old session answers it with a refusal or ends first. Either way the
    // new credential did not make the old session act.
    assert!(status == 202 || status == 404, "{status}");
    if status == 202 {
        while let Some(f) = old.recv() {
            if f["id"] == "x1" {
                assert_eq!(f["ok"], false, "{f}");
                assert_eq!(f["error"]["code"], "refused", "{f}");
                assert!(f.to_string().contains("was replaced"), "{f}");
                break;
            }
            // the end of the session by the idle look comes as a refusal that names no request
            if f["type"] == "refusal" && f["rule"] == "credential" {
                break;
            }
        }
    }
    let mut new = Sse::open(&rig.net, "alice", &new_token);
    new.recv().unwrap();
    let history = new.request("history", json!({"room": "rev", "last": 5}));
    assert!(
        !history.to_string().contains("into the old stream"),
        "{history}"
    );
}

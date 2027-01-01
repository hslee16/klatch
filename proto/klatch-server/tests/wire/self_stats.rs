//! `klatch stats --me` through the daemon (#3066): a member reads its own numbers and nobody else's. The member is the
//! connection's, so the request has no way to name another.

#![cfg(unix)]

use crate::ENV;
use crate::keyless_worker_cli::{World, said};
use klatch::client::{Client, Identity, PostRequest};
use serde_json::{Value, json};

fn mine(w: &World, bundle: &std::path::Path, extra: &[&str]) -> Value {
    let mut args = vec!["stats", "--me", "--json"];
    args.extend_from_slice(extra);
    let o = w.worker(bundle, true, &args);
    assert!(o.status.success(), "{}", said(&o));
    serde_json::from_slice(&o.stdout).unwrap_or_else(|e| panic!("{e}: {}", said(&o)))
}

fn rooms(v: &Value) -> Vec<&str> {
    v["rooms"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["room"].as_str().unwrap())
        .collect()
}

#[test]
fn a_keyless_worker_reads_its_own_numbers_and_only_those() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let w = World::new();
    let a = w.keyless_bundle("w-a");
    let b = w.keyless_bundle("w-b");
    for bundle in [&a, &b] {
        assert!(w.worker(bundle, true, &["join", "r"]).status.success());
    }
    assert!(w.worker(&b, true, &["join", "only-b"]).status.success());
    for body in ["one SECRET-BODY", "two"] {
        assert!(w.worker(&a, true, &["post", "r", body]).status.success());
    }
    let claimed = w.worker(&b, true, &["claim", "r", "src/theirs.rs", "--ttl", "120"]);
    assert!(claimed.status.success(), "{}", said(&claimed));

    let of_a = mine(&w, &a, &[]);
    assert_eq!(of_a["member"], "w-a", "{of_a}");
    assert_eq!(rooms(&of_a), ["r"], "only the rooms it joined: {of_a}");
    assert_eq!(of_a["rooms"][0]["posts"], 2, "{of_a}");
    assert_eq!(of_a["rooms"][0]["claims"], json!([]), "{of_a}");
    let shown = of_a.to_string();
    for other in ["w-b", "theirs", "SECRET-BODY"] {
        assert!(!shown.contains(other), "{other} in {shown}");
    }

    let of_b = mine(&w, &b, &[]);
    assert_eq!(of_b["member"], "w-b", "{of_b}");
    assert_eq!(rooms(&of_b), ["only-b", "r"], "{of_b}");
    assert!(of_b.to_string().contains("src/theirs.rs"), "{of_b}");
    assert_eq!(rooms(&mine(&w, &b, &["only-b"])), ["only-b"]);

    let text = w.worker(&a, true, &["stats", "--me"]);
    assert!(text.status.success(), "{}", said(&text));
    assert!(said(&text).contains("r"), "{}", said(&text));
    assert!(!said(&text).contains("theirs"), "{}", said(&text));

    // there is no parameter that names a member: a request that tries is refused, not answered for either
    let mut peer = Client::connect_socket(&w.sock(), &Identity::name("peer")).unwrap();
    peer.join("r").unwrap();
    peer.post(PostRequest::new("r", "hi")).unwrap();
    for params in [
        json!({"member": "w-b"}),
        json!({"room": "r", "member": "w-b"}),
    ] {
        let err = peer.request("self_stats", params.clone()).unwrap_err();
        let err = err.to_string();
        assert!(err.contains("invalid_params"), "{params}: {err}");
        assert!(!err.contains("theirs"), "{err}");
    }
    let own = peer.request("self_stats", json!({})).unwrap();
    assert_eq!(own["stats"]["member"], "peer", "{own}");
    assert!(!own.to_string().contains("theirs"), "{own}");
}

#[test]
fn a_pair_room_of_other_members_is_left_out() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let w = World::new();
    let a = w.keyless_bundle("w-a");
    let b = w.keyless_bundle("w-b");
    let c = w.keyless_bundle("w-c");
    assert!(w.worker(&c, true, &["join", "r"]).status.success());
    let sent = w.worker(&b, true, &["dm", "w-c", "private"]);
    assert!(sent.status.success(), "{}", said(&sent));
    assert_eq!(rooms(&mine(&w, &a, &["dm.w-b.w-c"])), Vec::<&str>::new());
}

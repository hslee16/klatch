//! `klatch stats --scope` over the daemon (#3067): the worker side holds only the stats bundle and `KLATCH_SOCKET`.

#![cfg(unix)]

use crate::ENV;
use crate::keyless_worker_cli::{World, launcher};
use klatch::client::{Client, Identity};
use klatch::keys::{Bundle, Token};
use std::path::PathBuf;
use std::process::Output;

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

/// Posts in two rooms, then a stats credential for `listed`. The caller holds ENV.
fn stats_bundle(w: &World, listed: &str) -> (PathBuf, String) {
    let writer = w.keyless_bundle("writer");
    for (room, words) in [("seen", "SECRETWORDS"), ("hidden", "HIDDENWORDS")] {
        let o = w.worker(&writer, true, &["join", room]);
        assert!(o.status.success(), "{}", text(&o));
        let o = w.worker(&writer, true, &["post", room, words]);
        assert!(o.status.success(), "{}", text(&o));
    }
    let token = w
        .gateway()
        .admin_issue_stats_credential(&launcher(), "orch", &[listed.to_string()], 3600)
        .unwrap()
        .to_text();
    let bundle = Bundle {
        member: "orch".to_string(),
        token: Token::parse(&token).unwrap(),
        store_key: None,
        label_keys: vec![],
    };
    let path = w.worker_home().join("orch.bundle");
    bundle.write(&path).unwrap();
    (path, token.to_string())
}

#[test]
fn it_reads_the_listed_room_and_nothing_else_until_revoked() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let w = World::new();
    let (b, token) = stats_bundle(&w, "seen");

    let o = w.worker(&b, true, &["stats", "--scope", "--json"]);
    assert!(o.status.success(), "{}", text(&o));
    let shown = text(&o);
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["version"], 1);
    assert_eq!(v["rooms"][0]["room"], "seen");
    for leak in ["SECRETWORDS", "HIDDENWORDS", "hidden", token.as_str()] {
        assert!(!shown.contains(leak), "leaked {leak}: {shown}");
    }
    let o = w.worker(&b, true, &["stats", "--scope"]);
    assert!(text(&o).contains("room seen"), "{}", text(&o));
    let o = w.worker(&b, true, &["stats", "--scope", "--room", "hidden"]);
    assert!(!o.status.success(), "{}", text(&o));
    assert!(!text(&o).contains("hidden"), "{}", text(&o));

    // the token opens no member session and no member command
    assert!(Client::connect_socket(&w.sock(), &Identity::credential("orch", &token)).is_err());
    for args in [vec!["post", "seen", "x"], vec!["read", "seen"]] {
        let o = w.worker(&b, true, &args);
        assert!(!o.status.success(), "{args:?}: {}", text(&o));
    }

    w.gateway()
        .admin_revoke_credential(&launcher(), "orch")
        .unwrap();
    let o = w.worker(&b, true, &["stats", "--scope"]);
    assert!(
        !o.status.success() && text(&o).contains("revoked"),
        "{}",
        text(&o)
    );
}

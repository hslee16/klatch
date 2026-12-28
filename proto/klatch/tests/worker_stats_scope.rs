//! `klatch worker issue --stats ROOM[,ROOM]` (#3067): the human issues a read-only stats credential. Its bundle holds
//! no key, it does nothing as a member, and a worker (no terminal of its own) cannot issue one.

mod common;
use common::*;
use std::process::Output;

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

fn issue(h: &Home, member: &str, rooms: &str, extra: &[&str]) -> (Output, std::path::PathBuf) {
    let out = h.0.join(format!("{member}.bundle"));
    let mut args = vec![
        "worker",
        "issue",
        member,
        "--stats",
        rooms,
        "--out",
        out.to_str().unwrap(),
    ];
    args.extend_from_slice(extra);
    (h.launcher(&args), out)
}

#[test]
fn the_bundle_holds_a_token_and_no_key_and_the_listing_names_the_rooms() {
    let h = Home::new();
    h.ok("alice", &["post", "r", "hello"]);
    let (o, b) = issue(&h, "orch", "r,s", &[]);
    assert!(o.status.success(), "{}", text(&o));
    let bundle = std::fs::read_to_string(&b).unwrap();
    assert!(bundle.contains("klatch-bundle 2") && !bundle.contains("\nstore "));
    let shown = text(&h.launcher(&["worker", "list"]));
    assert!(shown.contains("orch\tlive\tstats r,s"), "{shown}");
    let o = h.launcher(&["worker", "revoke", "orch"]);
    assert!(o.status.success(), "{}", text(&o));
    let shown = text(&h.launcher(&["worker", "list"]));
    assert!(shown.contains("orch\trevoked\tstats r,s"), "{shown}");
}

#[test]
fn a_worker_cannot_issue_a_stats_credential() {
    let h = Home::new();
    h.ok("alice", &["post", "r", "hello"]);
    let b = h.0.join("w.bundle");
    let o = h.launcher(&[
        "worker",
        "issue",
        "w-1",
        "--clearance",
        "public",
        "--out",
        b.to_str().unwrap(),
    ]);
    assert!(o.status.success(), "{}", text(&o));
    let out = h.0.join("never.bundle");
    let o = h.worker(
        &b,
        &[
            "worker",
            "issue",
            "orch",
            "--stats",
            "r",
            "--out",
            out.to_str().unwrap(),
        ],
    );
    assert!(
        !o.status.success() && text(&o).contains("real terminal"),
        "{}",
        text(&o)
    );
    assert!(!out.exists());
}

#[test]
fn a_stats_bundle_acts_as_no_member() {
    let h = Home::new();
    h.ok("alice", &["post", "r", "hello"]);
    let (o, b) = issue(&h, "orch", "r", &[]);
    assert!(o.status.success(), "{}", text(&o));
    for args in [
        vec!["post", "r", "x"],
        vec!["read", "r"],
        vec!["stats", "r"],
    ] {
        let o = h.worker(&b, &args);
        assert!(!o.status.success(), "{args:?}: {}", text(&o));
    }
}

#[test]
fn stats_does_not_mix_with_a_member_credential_s_flags() {
    let h = Home::new();
    for extra in [
        vec!["--clearance", "public"],
        vec!["--parent", "lead"],
        vec!["--keyless"],
        vec!["--max-life", "60"],
    ] {
        let (o, b) = issue(&h, "orch", "r", &extra);
        assert!(
            !o.status.success() && !b.exists(),
            "{extra:?}: {}",
            text(&o)
        );
    }
}

#[test]
fn stats_scope_needs_the_daemon() {
    let h = Home::new();
    h.ok("alice", &["post", "r", "hello"]);
    let (_, b) = issue(&h, "orch", "r", &[]);
    let o = h.worker(&b, &["stats", "--scope"]);
    assert!(
        !o.status.success() && text(&o).contains("KLATCH_SOCKET"),
        "{}",
        text(&o)
    );
}

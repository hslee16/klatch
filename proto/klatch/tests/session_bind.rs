//! #3185: `klatch session bind --session-id ID --harness-pid PID` is what the Pi and omp extension calls once per session.
//! It records the harness process so the lease rules can see that the session ended, and notes the session id for the
//! member. The pid is never trusted: only a process above the command (the extension runs klatch as a child, so the harness
//! is an ancestor) is recorded, so a member can name its own harness and nothing else.
mod common;

use common::*;

const SESSION: &str = "0b1f3c2e-aaaa-4bbb-8ccc-123456789abc";

fn records(h: &Home) -> Vec<std::path::PathBuf> {
    let dir = h.0.join("harness").join("piomp");
    std::fs::read_dir(dir)
        .map(|d| d.flatten().map(|e| e.path()).collect())
        .unwrap_or_default()
}

fn text(o: &std::process::Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

#[test]
fn the_test_process_is_an_ancestor_of_the_command_so_it_is_recorded() {
    let h = Home::new();
    h.ok("pi-a", &["join", "lobby"]);
    let me = std::process::id().to_string();
    let o = h.run(
        "pi-a",
        &[
            "session",
            "bind",
            "--session-id",
            SESSION,
            "--harness-pid",
            &me,
        ],
    );
    assert!(o.status.success(), "{}", text(&o));
    let files = records(&h);
    assert_eq!(files.len(), 1, "{files:?}");
    let v: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&files[0]).unwrap()).unwrap();
    assert_eq!(v["pid"].as_u64().unwrap().to_string(), me);
    assert_eq!(v["sessionId"], SESSION);
    assert!(v["program"].as_str().is_some_and(|p| !p.is_empty()), "{v}");
    assert!(
        v["procStart"].as_str().is_some_and(|p| !p.is_empty()),
        "{v}"
    );
}

#[test]
fn a_live_process_that_is_not_an_ancestor_is_refused_and_nothing_is_written() {
    let h = Home::new();
    h.ok("pi-a", &["join", "lobby"]);
    // someone else's process of the same user: alive, but not above the command
    h.ok("pi-b", &["join", "lobby"]);
    let mut other = h.spawn("pi-b", &["wait", "lobby", "--timeout", "30"]);
    let pid = other.id().to_string();
    let o = h.run(
        "pi-a",
        &[
            "session",
            "bind",
            "--session-id",
            SESSION,
            "--harness-pid",
            &pid,
        ],
    );
    let _ = other.kill();
    let _ = other.wait();
    assert!(!o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("not a process above"), "{}", text(&o));
    assert!(records(&h).is_empty(), "nothing is written");
}

#[test]
fn the_commands_own_pid_and_a_missing_pid_are_refused() {
    let h = Home::new();
    h.ok("pi-a", &["join", "lobby"]);
    for pid in ["999999", "0", "1x"] {
        let o = h.run(
            "pi-a",
            &[
                "session",
                "bind",
                "--session-id",
                SESSION,
                "--harness-pid",
                pid,
            ],
        );
        assert!(!o.status.success(), "{pid}: {}", text(&o));
    }
    assert!(records(&h).is_empty());
}

#[test]
fn a_session_id_that_is_not_a_plain_id_is_refused() {
    let h = Home::new();
    h.ok("pi-a", &["join", "lobby"]);
    let me = std::process::id().to_string();
    for bad in ["", "has space", "semi;colon", &"x".repeat(200)] {
        let o = h.run(
            "pi-a",
            &["session", "bind", "--session-id", bad, "--harness-pid", &me],
        );
        assert!(!o.status.success(), "{bad:?}: {}", text(&o));
    }
    assert!(records(&h).is_empty());
}

#[test]
fn a_session_already_noted_for_another_member_is_refused() {
    // the id of a session another member holds must not be taken over by naming it
    let h = Home::new();
    h.ok("pi-a", &["join", "lobby"]);
    h.ok("pi-b", &["join", "lobby"]);
    let me = std::process::id().to_string();
    let first = h.run(
        "pi-a",
        &[
            "session",
            "bind",
            "--session-id",
            SESSION,
            "--harness-pid",
            &me,
        ],
    );
    assert!(first.status.success(), "{}", text(&first));
    let second = h.run(
        "pi-b",
        &[
            "session",
            "bind",
            "--session-id",
            SESSION,
            "--harness-pid",
            &me,
        ],
    );
    assert!(!second.status.success(), "{}", text(&second));
    assert!(
        text(&second).contains("another member"),
        "{}",
        text(&second)
    );
}

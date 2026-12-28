//! `klatch wake --addressed` (#3078): the watcher the Pi and omp extension runs while its session is idle. It exits 2 with
//! the content-free pointer only for mail addressed to the member (a DM, a mention, or an ask routed to it); other mail
//! stays unread and unmarked. It has no timeout by default and ends when the process that started it is gone.
mod common;

use common::*;
use std::process::{Command, Stdio};
use std::time::Duration;

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

fn joined() -> Home {
    let h = Home::new();
    h.ok("alice", &["join", "r"]);
    h.ok("bob", &["join", "r"]);
    h
}

#[test]
fn a_mention_exits_two_with_a_pointer_and_no_content_and_never_twice() {
    let h = joined();
    h.ok("bob", &["post", "r", "secret plan @alice"]);
    let o = h.run("alice", &["wake", "--addressed", "--timeout", "10"]);
    assert_eq!(o.status.code(), Some(2));
    let err = text(&o.stderr);
    assert!(err.starts_with("[klatch]"), "{err}");
    assert!(err.contains("--discover read r"), "{err}");
    assert!(!err.contains("secret plan"), "content leaked: {err}");
    let again = h.run("alice", &["wake", "--addressed", "--timeout", "1"]);
    assert_eq!(again.status.code(), Some(0), "{}", text(&again.stderr));
}

#[test]
fn mail_for_nobody_in_particular_does_not_wake_and_a_later_mention_does() {
    let h = joined();
    h.ok("bob", &["post", "r", "just talking"]);
    h.ok("bob", &["post", "r", "@all a broadcast"]);
    h.ok("bob", &["post", "r", "for @carol only"]);
    let o = h.run("alice", &["wake", "--addressed", "--timeout", "1"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    assert!(o.stderr.is_empty(), "{}", text(&o.stderr));
    h.ok("bob", &["post", "r", "now you @alice"]);
    let o = h.run("alice", &["wake", "--addressed", "--timeout", "10"]);
    assert_eq!(o.status.code(), Some(2), "{}", text(&o.stderr));
}

#[test]
fn a_dm_wakes_without_a_mention() {
    let h = joined();
    h.ok("bob", &["dm", "alice", "private words"]);
    let o = h.run("alice", &["wake", "--addressed", "--timeout", "10"]);
    assert_eq!(o.status.code(), Some(2));
    let err = text(&o.stderr);
    assert!(err.contains("--discover read dm."), "{err}");
    assert!(!err.contains("private words"), "content leaked: {err}");
}

#[test]
fn it_ends_when_the_process_that_started_it_is_gone() {
    let h = joined();
    // a shell starts the watcher in the background, prints its pid, stays a moment and exits: the watcher is orphaned
    let script = format!(
        "'{bin}' wake --addressed >/dev/null 2>&1 </dev/null & echo $!; sleep 2",
        bin = env!("CARGO_BIN_EXE_klatch")
    );
    let out = Command::new("sh")
        .args(["-c", &script])
        .env_remove("KLATCH_IDENTITY_FILE")
        .env("KLATCH_HOME", &h.0)
        .env("KLATCH_KEY_DIR", h.0.join("keys"))
        .env("KLATCH_NAME", "alice")
        .output()
        .unwrap();
    let pid = text(&out.stdout).trim().to_string();
    let alive = || {
        Command::new("kill")
            .args(["-0", &pid])
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success()
    };
    let mut gone = false;
    for _ in 0..30 {
        if !alive() {
            gone = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    if !gone {
        let _ = Command::new("kill").args(["-9", &pid]).status();
    }
    assert!(gone, "the watcher outlived the process that started it");
}

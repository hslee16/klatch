//! `klatch wait` ends early for an asker whose process has exited once, not at every later call (#2379). The asker
//! is a session whose registry record names a process that has already ended, which the liveness probe reads as gone.
mod common;

use common::*;
use std::process::{Command, Stdio};

/// The pid of a process that has run and been reaped.
fn dead_pid() -> u32 {
    let mut child = Command::new(env!("CARGO_BIN_EXE_klatch"))
        .arg("--version")
        .env_remove("KLATCH_IDENTITY_FILE")
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let pid = child.id();
    child.wait().unwrap();
    pid
}

/// `name` starts a session (the hook records it) whose process is then gone.
fn dead_session(h: &Home, name: &str) {
    let sid = format!("sess-{name}");
    let o = hook_as_session(h, Some(name), &sid, &["hook", "--event", "SessionStart"]);
    assert!(o.status.success(), "{o:?}");
    let dir = h.0.join(".claude").join("sessions");
    std::fs::create_dir_all(&dir).unwrap();
    let pid = dead_pid();
    let domain = klatch::harness::this_pid_domain();
    let record = format!(
        r#"{{"pid":{pid},"sessionId":"{sid}","cwd":"/w","name":"{name}","procStart":"Mon Jan 1 00:00:00 2001","pidDomain":"{domain}"}}"#
    );
    std::fs::write(dir.join(format!("{pid}.json")), record).unwrap();
}

/// A klatch command with the home the registry is under.
fn klatch(h: &Home, who: &str, args: &[&str]) -> String {
    let o = h.run_at(who, args, &h.0, &h.0);
    assert!(o.status.success(), "{who} {args:?}: {o:?}");
    String::from_utf8_lossy(&o.stdout).into_owned()
}

/// `asker` posts ask number `seq` and every helper answers it. The caller then reads the room, so that nothing unread is
/// left to wake its wait.
fn ask_and_answer(h: &Home, asker: &str, seq: i64, helpers: &[&str]) {
    klatch(h, asker, &["post", "lobby", "seeking: a thing"]);
    let answer = format!("answer to #{seq}: here");
    for helper in helpers {
        klatch(h, helper, &["post", "lobby", &answer]);
    }
}

fn catch_up(h: &Home, who: &str) {
    klatch(h, who, &["read", "lobby"]);
}

fn wait(h: &Home, who: &str) -> String {
    klatch(h, who, &["wait", "lobby", "--timeout", "1"])
}

const EXITED: &str = "[klatch wait: asker-exited room=lobby";
const TIMEOUT: &str = "[klatch wait: timeout room=lobby";

fn room(h: &Home, members: &[&str]) {
    for m in members {
        klatch(h, m, &["join", "lobby"]);
    }
}

#[test]
fn an_exited_asker_ends_one_wait_and_not_the_next_ones() {
    let h = Home::new();
    room(&h, &["alice", "bob"]);
    dead_session(&h, "alice");
    ask_and_answer(&h, "alice", 1, &["bob"]);
    catch_up(&h, "bob");
    let first = wait(&h, "bob");
    assert!(first.contains(EXITED), "{first}");
    assert!(first.contains("alice has exited"), "{first}");
    for _ in 0..2 {
        let again = wait(&h, "bob");
        assert!(!again.contains(EXITED), "told once: {again}");
        assert!(again.contains(TIMEOUT), "{again}");
        assert!(
            again.contains("alice has exited"),
            "the timeout still names it (DESIGN item 89): {again}"
        );
    }
}

#[test]
fn a_new_exited_asker_ends_a_wait_again_and_only_it_is_named() {
    let h = Home::new();
    room(&h, &["alice", "bob", "carol"]);
    dead_session(&h, "alice");
    ask_and_answer(&h, "alice", 1, &["bob"]);
    catch_up(&h, "bob");
    assert!(wait(&h, "bob").contains(EXITED));
    dead_session(&h, "carol");
    ask_and_answer(&h, "carol", 3, &["bob"]);
    catch_up(&h, "bob");
    let next = wait(&h, "bob");
    assert!(next.contains(EXITED), "{next}");
    assert!(next.contains("carol has exited"), "{next}");
    assert!(!next.contains("alice has exited"), "{next}");
    assert!(!wait(&h, "bob").contains(EXITED));
}

#[test]
fn each_helper_is_told_for_itself() {
    let h = Home::new();
    room(&h, &["alice", "bob", "dana"]);
    dead_session(&h, "alice");
    ask_and_answer(&h, "alice", 1, &["bob", "dana"]);
    catch_up(&h, "bob");
    catch_up(&h, "dana");
    assert!(wait(&h, "bob").contains(EXITED));
    let other = wait(&h, "dana");
    assert!(other.contains(EXITED), "{other}");
    assert!(!wait(&h, "dana").contains(EXITED));
}

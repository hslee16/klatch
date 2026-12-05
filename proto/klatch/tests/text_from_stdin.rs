//! Message text can come from standard input, so private text never has to be a process argument (#2247).
//! A lone `-` where the text goes means "read the text from stdin" (post, dm, ask, answer, status, claim --reason).
//! Text given as an argument stays working, and SECURITY.md says plainly that it is visible to other users.
mod common;

use common::*;
use std::io::Write;
use std::process::{Command, Stdio};

const MARKER: &str = "stdin-marker-5521-private";

fn joined(h: &Home) {
    h.ok("alice", &["join", "r"]);
    h.ok("bob", &["join", "r"]);
}

#[test]
fn post_reads_its_text_from_stdin_when_the_text_is_a_lone_hyphen() {
    let h = Home::new();
    joined(&h);
    let o = h.run_stdin("alice", &["post", "r", "-"], &format!("{MARKER} one\n"));
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let seen = h.ok("bob", &["read", "r"]);
    assert!(seen.contains(&format!("{MARKER} one")), "bob saw: {seen}");
}

#[test]
fn stdin_text_keeps_its_inner_lines() {
    let h = Home::new();
    joined(&h);
    let o = h.run_stdin("alice", &["post", "r", "-"], "first\nsecond\n");
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let seen = h.ok("bob", &["read", "r"]);
    assert!(seen.contains("first"), "{seen}");
    assert!(seen.contains("second"), "{seen}");
}

#[test]
fn an_argument_text_still_works() {
    let h = Home::new();
    joined(&h);
    h.ok("alice", &["post", "r", "plain", "words"]);
    let seen = h.ok("bob", &["read", "r"]);
    assert!(seen.contains("plain words"), "{seen}");
}

#[test]
fn dm_status_and_ask_read_stdin_too() {
    let h = Home::new();
    joined(&h);
    let o = h.run_stdin("alice", &["dm", "bob", "-"], &format!("{MARKER} dm"));
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let seen = h.ok("bob", &["read", "dm.alice.bob"]);
    assert!(seen.contains(&format!("{MARKER} dm")), "{seen}");

    let o = h.run_stdin("alice", &["status", "r", "-"], &format!("{MARKER} st"));
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let who = h.ok("bob", &["who", "r"]);
    assert!(who.contains(&format!("{MARKER} st")), "{who}");

    let o = h.run_stdin("alice", &["ask", "r", "-"], &format!("{MARKER} ask"));
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let seen = h.ok("bob", &["read", "r"]);
    assert!(seen.contains(&format!("seeking: {MARKER} ask")), "{seen}");
}

#[test]
fn claim_reason_reads_stdin_when_it_is_a_lone_hyphen() {
    let h = Home::new();
    joined(&h);
    let o = h.run_stdin(
        "alice",
        &["claim", "r", "some/path", "--reason", "-"],
        &format!("{MARKER} why"),
    );
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let claims = h.ok("bob", &["claims", "r"]);
    assert!(claims.contains(&format!("{MARKER} why")), "{claims}");
}

#[test]
fn empty_stdin_text_is_refused_and_posts_nothing() {
    let h = Home::new();
    joined(&h);
    let o = h.run_stdin("alice", &["post", "r", "-"], "\n");
    assert!(!o.status.success());
    assert!(
        String::from_utf8_lossy(&o.stderr).contains("stdin"),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    let seen = h.ok("bob", &["read", "r"]);
    assert!(!seen.contains("alice"), "{seen}");
}

/// The point of the route: while the command waits for its text, the process arguments (what `ps` shows) do not
/// hold the text, and after the text is sent the arguments still do not.
#[test]
fn the_text_never_reaches_the_process_arguments() {
    let h = Home::new();
    joined(&h);
    let mut child = h.spawn("alice", &["post", "r", "-"]);
    let pid = child.id().to_string();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(MARKER.as_bytes()).unwrap();
    stdin.flush().unwrap();
    // stdin stays open: the command is blocked reading it, alive, and its arguments can be read
    let ps = Command::new("ps")
        .args(["-o", "args=", "-p", &pid])
        .stdout(Stdio::piped())
        .output()
        .unwrap();
    let args = String::from_utf8_lossy(&ps.stdout).into_owned();
    assert!(args.contains("post"), "ps showed: {args:?}");
    assert!(
        !args.contains(MARKER),
        "the text is in the arguments: {args}"
    );
    drop(stdin);
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let seen = h.ok("bob", &["read", "r"]);
    assert!(seen.contains(MARKER), "the text was not posted: {seen}");
}

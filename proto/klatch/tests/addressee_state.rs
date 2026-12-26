//! `post` and `ask` say what klatch knows about each addressee at post time (#3252): seen just now, idle, or gone.
//! It never says the message was read.
mod common;

use common::*;

fn stderr(o: &std::process::Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn world() -> Home {
    let h = Home::new();
    h.ok("bob", &["join", "lobby"]);
    h.ok("landing", &["join", "lobby"]);
    h
}

#[test]
fn a_post_naming_a_member_seen_just_now_says_so() {
    let h = world();
    let err = stderr(&h.run("landing", &["post", "lobby", "@bob hi"]));
    assert_has(&err, &["@bob was seen", "not proof"]);
}

#[test]
fn an_ask_naming_a_member_seen_just_now_says_so() {
    let h = world();
    let err = stderr(&h.run("landing", &["ask", "lobby", "@bob review: PR 1"]));
    assert_has(&err, &["@bob was seen", "not proof"]);
}

#[test]
fn an_ask_to_a_member_seen_just_now_says_so() {
    let h = world();
    let err = stderr(&h.run("landing", &["ask", "--to", "bob", "review: PR 1"]));
    assert_has(&err, &["@bob was seen", "not proof"]);
}

#[test]
fn an_ask_naming_a_gone_member_says_nobody_is_waiting() {
    let h = world();
    h.ok("bob", &["status", "lobby", "done", "leaving"]);
    let err = stderr(&h.run("landing", &["ask", "lobby", "@bob review: PR 1"]));
    assert_has(&err, &["bob said done", "no live session"]);
    assert_lacks(&err, &["@bob was seen"]);
}

#[test]
fn a_dm_to_a_member_seen_just_now_says_so_without_claiming_it_was_read() {
    let h = Home::new();
    h.ok("alice", &["join", "lobby"]);
    h.ok("bob", &["join", "lobby"]);
    let out = h.run("alice", &["dm", "bob", "please reply"]);
    assert!(out.status.success(), "{out:?}");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("@bob was seen "), "{err}");
    assert!(err.contains("not proof it has read this"), "{err}");
}

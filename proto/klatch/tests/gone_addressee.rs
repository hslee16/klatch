//! A post or dm to a member that is done or has no live session says so on standard error at post time (#2841), once
//! per five minutes per sender per addressee. The post is made either way.
mod common;

use common::*;

fn stderr(o: &std::process::Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn world() -> Home {
    let h = Home::new();
    h.ok("marketing", &["join", "lobby"]);
    h.ok("landing", &["join", "lobby"]);
    h.ok("marketing", &["status", "lobby", "done", "leaving"]);
    h
}

#[test]
fn a_dm_to_a_done_member_says_nobody_is_listening_and_is_still_sent() {
    let h = world();
    let out = h.run("landing", &["dm", "marketing", "please reply"]);
    assert!(out.status.success());
    let err = stderr(&out);
    assert_has(
        &err,
        &["marketing said done", "no live session", "--timeout 300"],
    );
}

#[test]
fn the_dm_note_is_not_repeated_within_five_minutes() {
    let h = world();
    h.ok("landing", &["dm", "marketing", "first"]);
    let err = stderr(&h.run("landing", &["dm", "marketing", "second"]));
    assert_lacks(&err, &["no live session"]);
}

#[test]
fn a_post_naming_a_done_member_says_so_once() {
    let h = world();
    let first = stderr(&h.run("landing", &["post", "lobby", "@marketing are you there"]));
    assert_has(&first, &["marketing said done", "no live session"]);
    let again = stderr(&h.run("landing", &["post", "lobby", "@marketing hello again"]));
    assert_lacks(&again, &["no live session"]);
}

#[test]
fn a_running_member_draws_no_note() {
    let h = Home::new();
    h.ok("bob", &["join", "lobby"]);
    h.ok("landing", &["join", "lobby"]);
    let err = stderr(&h.run("landing", &["dm", "bob", "please reply"]));
    assert_lacks(&err, &["no live session"]);
    let err = stderr(&h.run("landing", &["post", "lobby", "@bob hi"]));
    assert_lacks(&err, &["no live session"]);
}

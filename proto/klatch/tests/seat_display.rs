//! `who` shows the seat a typed name is and who holds it, and a post to a persistent seat nobody holds says its mail is
//! kept for the next claim (#2771). A name with no seat is ephemeral and its ended session is said to be gone.
mod common;

use common::*;

fn hook(h: &Home, name: &str, sid: &str, event: &str) -> std::process::Output {
    let input = format!(r#"{{"session_id":"{sid}","hook_event_name":"{event}"}}"#);
    let args = ["hook", "--event", event];
    let mut c = h.command_at(name, &args, &h.0, &h.0);
    use std::io::Write;
    use std::process::Stdio;
    let mut child = c
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

fn out(o: &std::process::Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn err(o: &std::process::Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn who_shows_the_seat_and_its_holder_then_unheld_after_the_session_ends() {
    let h = Home::new().with_store();
    hook(&h, "landing", "sess-one-abcdef", "SessionStart");
    let who = out(&h.run("landing", &["who", "lobby"]));
    assert_has(&who, &["seat: persistent, held by session sess-one"]);
    hook(&h, "landing", "sess-one-abcdef", "SessionEnd");
    let who = out(&h.run("landing", &["who", "lobby"]));
    assert_has(&who, &["seat: persistent, unheld"]);
}

#[test]
fn a_post_to_an_unheld_persistent_seat_says_the_mail_is_kept_for_the_next_claim() {
    let h = Home::new().with_store();
    hook(&h, "landing", "sess-one-abcdef", "SessionStart");
    hook(&h, "landing", "sess-one-abcdef", "SessionEnd");
    h.ok("bob", &["join", "lobby"]);
    let note = err(&h.run("bob", &["post", "lobby", "@landing are you there"]));
    assert_has(&note, &["persistent seat", "klatch seat claim landing"]);
    // once per five minutes per addressee: the same rate limit as every other gone note
    let again = err(&h.run("bob", &["post", "lobby", "@landing hello again"]));
    assert_lacks(&again, &["persistent seat"]);
}

#[test]
fn a_post_to_an_ended_name_with_no_seat_says_it_was_ephemeral() {
    let h = Home::new();
    h.ok("marketing-21", &["join", "lobby"]);
    h.ok(
        "marketing-21",
        &["status", "lobby", "done", "session ended"],
    );
    h.ok("bob", &["join", "lobby"]);
    let note = err(&h.run("bob", &["post", "lobby", "@marketing-21 ping"]));
    assert_has(
        &note,
        &["ephemeral name", "a restarted session is a new name"],
    );
}

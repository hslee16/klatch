//! Dynamic seats (#2771): a parent spawns a named seat, the child session claims it with `KLATCH_SEAT=dynamic` and the
//! typed name, the parent releases it with `klatch seat release NAME` (or ends, which releases what it left), a
//! parent holds at most eight, and unread mail the child leaves is a content-free line to the parent.
mod common;

use common::*;

fn text(o: &std::process::Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

/// A hook of the child session `sid` under the typed name `name`, with `KLATCH_SEAT` as given.
fn child_hook(
    h: &Home,
    name: &str,
    sid: &str,
    seat: Option<&str>,
    event: &str,
) -> std::process::Output {
    use std::io::Write;
    use std::process::Stdio;
    let input = format!(r#"{{"session_id":"{sid}","hook_event_name":"{event}"}}"#);
    let mut c = h.command_at(name, &["hook", "--event", event], &h.0, &h.0);
    if let Some(v) = seat {
        c.env("KLATCH_SEAT", v);
    }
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

fn spawn(h: &Home, parent: &str, name: &str) -> std::process::Output {
    h.run(
        parent,
        &["seat", "spawn", "--name", name, "--kind", "dynamic"],
    )
}

fn parent_hook(h: &Home, event: &str) -> String {
    let o = hook_as_session(h, Some("lead"), "lead-s1", &["hook", "--event", event]);
    text(&o)
}

#[test]
fn the_child_claims_a_spawned_seat_with_the_dynamic_word_and_the_typed_name_and_nothing_else_does()
{
    let h = Home::new();
    let out = spawn(&h, "lead", "review-3");
    assert!(out.status.success(), "{}", text(&out));
    assert!(text(&out).contains("KLATCH_SEAT=dynamic"), "{}", text(&out));
    // the typed name alone is refused: a spawned name is claimed only with the word
    let plain = child_hook(&h, "review-3", "c1", None, "SessionStart");
    assert!(
        text(&plain).contains("seat-not-spawned"),
        "{}",
        text(&plain)
    );
    // the word for a name nobody spawned is refused
    let stray = child_hook(&h, "made-up", "c1", Some("dynamic"), "SessionStart");
    assert!(
        text(&stray).contains("seat-not-spawned"),
        "{}",
        text(&stray)
    );
    // the pair claims it
    let ok = child_hook(&h, "review-3", "c1", Some("dynamic"), "SessionStart");
    assert!(!text(&ok).contains("seat-"), "{}", text(&ok));
    let again = child_hook(&h, "review-3", "c1", Some("dynamic"), "UserPromptSubmit");
    assert!(!text(&again).contains("seat-"), "{}", text(&again));
    // a second session on it is refused while the first lives
    let second = child_hook(&h, "review-3", "c2", Some("dynamic"), "SessionStart");
    assert!(text(&second).contains("seat-held"), "{}", text(&second));
}

#[test]
fn a_parent_holds_at_most_eight_and_only_the_parent_releases() {
    let h = Home::new();
    for n in 0..8 {
        let out = spawn(&h, "lead", &format!("kid-{n}"));
        assert!(out.status.success(), "{n}: {}", text(&out));
    }
    let ninth = spawn(&h, "lead", "kid-8");
    assert!(!ninth.status.success());
    assert!(text(&ninth).contains("seat-cap"), "{}", text(&ninth));
    let stranger = h.run("intruder", &["seat", "release", "kid-0"]);
    assert!(!stranger.status.success());
    assert!(
        text(&stranger).contains("seat-not-parent"),
        "{}",
        text(&stranger)
    );
    let rel = h.run("lead", &["seat", "release", "kid-0"]);
    assert!(rel.status.success(), "{}", text(&rel));
    assert!(spawn(&h, "lead", "kid-9").status.success());
}

#[test]
fn a_release_unseats_the_child_and_forwards_a_content_free_line_once_to_the_parent() {
    let h = Home::new();
    h.ok("lead", &["join", "lobby"]);
    assert!(spawn(&h, "lead", "review-3").status.success());
    child_hook(&h, "review-3", "c1", Some("dynamic"), "SessionStart");
    h.ok("review-3", &["join", "lobby"]);
    h.ok("lead", &["post", "lobby", "SECRET-BODY for the reviewer"]);
    let rel = h.run("lead", &["seat", "release", "review-3"]);
    assert!(rel.status.success(), "{}", text(&rel));
    let child = child_hook(&h, "review-3", "c1", Some("dynamic"), "UserPromptSubmit");
    assert!(text(&child).contains("seat-released"), "{}", text(&child));
    let first = parent_hook(&h, "UserPromptSubmit");
    assert!(
        first.contains("seat review-3 was released with 1 unread message"),
        "{first}"
    );
    assert!(
        !first.contains("SECRET-BODY"),
        "a pointer, not a copy: {first}"
    );
    let second = parent_hook(&h, "UserPromptSubmit");
    assert!(!second.contains("seat review-3"), "said once: {second}");
}

#[test]
fn a_parent_that_ends_releases_its_unreleased_children() {
    let h = Home::new();
    h.ok("lead", &["join", "lobby"]);
    assert!(spawn(&h, "lead", "kid-a").status.success());
    assert!(spawn(&h, "lead", "kid-b").status.success());
    child_hook(&h, "kid-a", "c1", Some("dynamic"), "SessionStart");
    let end = hook_as_session(
        &h,
        Some("lead"),
        "lead-s1",
        &["hook", "--event", "SessionEnd"],
    );
    assert!(end.status.success(), "{}", text(&end));
    for kid in ["kid-a", "kid-b"] {
        let o = child_hook(&h, kid, "c1", Some("dynamic"), "UserPromptSubmit");
        assert!(text(&o).contains("seat-released"), "{kid}: {}", text(&o));
    }
    // nobody is left to tell: a restarted parent session hears of no forwarded mail
    let back = parent_hook(&h, "UserPromptSubmit");
    assert!(!back.contains("was released with"), "{back}");
}

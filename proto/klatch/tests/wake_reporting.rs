//! What klatch says about waking an idle member (#2324). klatch records no hook or channel that another session
//! runs, so `who`, `dm` and `ask` must not claim a wake they cannot know of.
mod common;

use common::*;

fn world() -> Home {
    let h = Home::new();
    for m in ["alice", "bob"] {
        h.ok(m, &["join", "lobby"]);
    }
    h
}

fn in_mode(h: &Home, name: &str, mode: &str) {
    let payload = format!(
        r#"{{"session_id":"s-{name}","hook_event_name":"PostToolUse","permission_mode":"{mode}"}}"#
    );
    let o = hook_with_payload(h, Some(name), &payload, &["hook", "--event", "PostToolUse"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
}

fn stderr_of(h: &Home, who: &str, args: &[&str]) -> String {
    let o = h.run(who, args);
    let e = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(o.status.success(), "{e}");
    e
}

#[test]
fn who_never_claims_a_wake_route_in_any_mode() {
    let h = world();
    for mode in ["bypassPermissions", "default"] {
        in_mode(&h, "bob", mode);
        let who = h.ok("alice", &["who", "lobby"]);
        let bob = who.lines().find(|l| l.starts_with("bob")).unwrap();
        assert_has(bob, &[&format!("mode: {mode} (wake: not verified)")]);
        assert_lacks(&who, &["wake: hook", "wake: nudge"]);
    }
}

const TOLD: &[&str] = &[
    "this may not wake bob",
    "cannot tell whether it has the inbox wake",
    "idle",
    "next prompt or tool call",
];

#[test]
fn a_dm_tells_the_sender_that_klatch_does_not_wake_the_recipient() {
    let h = world();
    let e = stderr_of(&h, "alice", &["dm", "bob", "ping"]);
    assert_has(&e, TOLD);
}

#[test]
fn a_private_ask_tells_the_sender_the_same() {
    let h = world();
    let e = stderr_of(&h, "alice", &["ask", "--to", "bob", "ping?"]);
    assert_has(&e, TOLD);
}

#[test]
fn a_refused_dm_prints_no_wake_note() {
    let h = world();
    let o = h.run("alice", &["dm", "alice", "ping"]);
    assert!(!o.status.success());
    assert_lacks(&String::from_utf8_lossy(&o.stderr), &["may not wake"]);
}

#[test]
fn an_ask_in_a_room_names_a_bypassing_member_without_promising_a_watcher() {
    let h = world();
    in_mode(&h, "bob", "bypassPermissions");
    for args in [
        &["ask", "lobby", "who has it?"][..],
        &["post", "lobby", "seeking: who has it now?"][..],
    ] {
        let e = stderr_of(&h, "alice", args);
        assert_has(&e, &["bob", "bypassPermissions", "cannot tell", "idle"]);
        assert_lacks(&e, &["it gets this from its hooks and the wake watcher"]);
    }
}

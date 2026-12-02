//! A session that starts while the admin has paused the rooms is told so (#2061), never that the rooms could not be
//! read: a pause is a standing condition the admin chose, not a fault.
mod common;

use common::*;

fn start(h: &Home, who: &str) -> String {
    h.ok(who, &["hook", "--event", "SessionStart"])
}

#[test]
fn a_session_start_in_a_paused_room_says_it_is_paused_and_not_that_the_rooms_could_not_be_read() {
    let h = Home::new();
    h.set_passphrase();
    h.ok("alice", &["join", "r"]);
    let r = h.admin(&["pause"], &["pause"]);
    assert!(r.ok(), "{}", r.text);
    let out = start(&h, "alice");
    assert!(!out.contains("could not read the rooms"), "#2061: {out}");
    assert!(out.contains("paused by the admin"), "{out}");
    assert!(!out.contains("klatch doctor"), "{out}");
}

#[test]
fn a_session_start_after_the_pause_is_lifted_digests_normally() {
    let h = Home::new();
    h.set_passphrase();
    h.ok("alice", &["join", "r"]);
    assert!(h.admin(&["pause"], &["pause"]).ok());
    assert!(h.admin(&["resume"], &["resume"]).ok());
    let out = start(&h, "alice");
    assert!(!out.contains("paused"), "{out}");
    assert!(!out.contains("could not read"), "{out}");
    assert!(out.contains("joined lobby as alice"), "{out}");
}

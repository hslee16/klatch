//! #3187: `klatch lease-grace ROOM SECS|off` is how the owner of a room (its creator) sets a shorter lease grace for it.
//! Nobody else may, never below 30 s, never longer than the grace in force.
mod common;

use common::*;

fn text(o: &std::process::Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

#[test]
fn the_owner_sets_and_clears_it() {
    let h = Home::new();
    h.ok("alice", &["join", "r"]);
    let out = h.ok("alice", &["lease-grace", "r", "60"]);
    assert!(out.contains("60"), "{out}");
    let off = h.ok("alice", &["lease-grace", "r", "off"]);
    assert!(off.contains("default"), "{off}");
}

#[test]
fn someone_who_did_not_create_the_room_is_refused() {
    let h = Home::new();
    h.ok("alice", &["join", "r"]);
    h.ok("bob", &["join", "r"]);
    let o = h.run("bob", &["lease-grace", "r", "60"]);
    assert!(!o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("room-owner"), "{}", text(&o));
}

#[test]
fn a_value_out_of_range_or_not_a_number_is_refused() {
    let h = Home::new();
    h.ok("alice", &["join", "r"]);
    for bad in ["29", "301", "0", "-1", "soon", ""] {
        let o = h.run("alice", &["lease-grace", "r", bad]);
        assert!(!o.status.success(), "{bad:?}: {}", text(&o));
    }
}

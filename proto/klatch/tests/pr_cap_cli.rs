//! #3062: the owner of a room may cap how many PRs are held by live `pr:` claims at once.
mod common;

use common::*;

fn room() -> Home {
    let h = Home::new();
    h.ok("alice", &["join", "r"]);
    h.ok("bob", &["join", "r"]);
    h
}

fn claim(h: &Home, who: &str, path: &str) -> (bool, String) {
    let o = h.run(who, &["claim", "r", path, "--shared"]);
    (
        o.status.success(),
        String::from_utf8_lossy(&o.stderr).into_owned(),
    )
}

#[test]
fn a_room_without_a_cap_takes_any_number_of_pr_claims() {
    let h = room();
    for n in 1..=4 {
        assert!(claim(&h, "bob", &format!("pr:{n}")).0);
    }
}

#[test]
fn a_cap_refuses_one_pr_more_and_says_what_to_do() {
    let h = room();
    let on = h.ok("alice", &["pr-cap", "r", "2"]);
    assert!(on.contains("at most 2"), "{on}");
    assert!(claim(&h, "alice", "pr:1").0);
    assert!(claim(&h, "bob", "pr:2").0);

    let (ok, err) = claim(&h, "bob", "pr:3");
    assert!(!ok, "{err}");
    assert!(
        err.contains("pr-cap") && err.contains("pr:1") && err.contains("review"),
        "{err}"
    );
    // the spelling does not get round it
    assert!(!claim(&h, "bob", "PR:3").0);

    // a PR already counted may be renewed, and other claims are not counted
    assert!(claim(&h, "bob", "pr:2").0);
    assert!(claim(&h, "bob", "src/a.rs").0);
    // another member's PR is refused as an ordinary conflict, not by the cap
    let (ok, err) = claim(&h, "bob", "pr:1");
    assert!(!ok && !err.contains("pr-cap"), "{err}");

    h.ok("bob", &["release", "r", "pr:2"]);
    assert!(claim(&h, "bob", "pr:3").0);

    h.ok("alice", &["pr-cap", "r", "off"]);
    assert!(claim(&h, "bob", "pr:4").0);
}

#[test]
fn only_the_owner_sets_it_and_only_a_positive_number_or_off() {
    let h = room();
    let o = h.run("bob", &["pr-cap", "r", "2"]);
    let err = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(!o.status.success() && err.contains("room-owner"), "{err}");
    for bad in ["0", "-1", "many"] {
        assert!(
            !h.run("alice", &["pr-cap", "r", bad]).status.success(),
            "{bad}"
        );
    }
}

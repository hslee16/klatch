//! #3098: `klatch claims --mine ROOM` lists only the caller's claims, and `klatch release --all ROOM` frees all of them (and only
//! them) without the side effects of a session end, so an adapter can hand work over in the middle of a session.
mod common;

use common::*;

fn paths(out: &str) -> Vec<String> {
    let mut v: Vec<String> = out
        .lines()
        .filter_map(|l| l.split('\t').next().map(str::to_string))
        .collect();
    v.sort();
    v
}

fn two_members_with_claims(h: &Home) {
    h.ok("a", &["join", "lobby"]);
    h.ok("b", &["join", "lobby"]);
    h.ok("a", &["claim", "lobby", "src/a1.rs"]);
    h.ok("a", &["claim", "lobby", "src/a2.rs"]);
    h.ok("b", &["claim", "lobby", "src/b1.rs"]);
}

#[test]
fn claims_mine_lists_exactly_the_callers_claims() {
    let h = Home::new();
    two_members_with_claims(&h);
    let mine = paths(&h.ok("a", &["claims", "lobby", "--mine"]));
    assert_eq!(mine, vec!["src/a1.rs", "src/a2.rs"], "{mine:?}");
    let all = paths(&h.ok("a", &["claims", "lobby"]));
    assert_eq!(all.len(), 3, "without --mine every claim shows: {all:?}");
}

#[test]
fn claims_mine_works_with_json() {
    let h = Home::new();
    two_members_with_claims(&h);
    let out = h.ok("b", &["claims", "lobby", "--mine", "--json"]);
    let rows: Vec<serde_json::Value> = out
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(rows.len(), 1, "{out}");
    assert_eq!(rows[0]["path"], "src/b1.rs");
    assert_eq!(rows[0]["owner"], "b");
}

#[test]
fn release_all_frees_only_the_callers_claims_including_an_ask_claim() {
    let h = Home::new();
    two_members_with_claims(&h);
    h.ok("b", &["ask", "lobby", "decision: A or B?"]);
    h.ok("a", &["claim", "lobby", "ask:1"]);
    let out = h.ok("a", &["release", "lobby", "--all"]);
    assert!(out.contains("3"), "it says how many it released: {out}");
    assert!(paths(&h.ok("a", &["claims", "lobby", "--mine"])).is_empty());
    let left = paths(&h.ok("b", &["claims", "lobby"]));
    assert_eq!(
        left,
        vec!["src/b1.rs"],
        "another member's claim stays: {left:?}"
    );
}

#[test]
fn release_all_carries_the_note_to_the_next_claimant() {
    let h = Home::new();
    two_members_with_claims(&h);
    h.ok("a", &["release", "lobby", "--all", "--note", "handed over"]);
    let out = h.ok("b", &["claim", "lobby", "src/a1.rs"]);
    assert!(
        out.contains("handed over"),
        "the next claimant reads the note: {out}"
    );
}

#[test]
fn release_all_does_not_end_the_session() {
    let h = Home::new();
    two_members_with_claims(&h);
    h.ok("a", &["release", "lobby", "--all"]);
    // still a member: it can claim again and the room still lists it
    h.ok("a", &["claim", "lobby", "src/a3.rs"]);
    assert_eq!(
        paths(&h.ok("a", &["claims", "lobby", "--mine"])),
        vec!["src/a3.rs"]
    );
}

#[test]
fn release_needs_a_path_or_all_and_not_both() {
    let h = Home::new();
    two_members_with_claims(&h);
    assert!(
        !h.run("a", &["release", "lobby"]).status.success(),
        "no path and no --all is refused"
    );
    assert!(
        !h.run("a", &["release", "lobby", "src/a1.rs", "--all"])
            .status
            .success(),
        "a path with --all is refused"
    );
    assert_eq!(
        paths(&h.ok("a", &["claims", "lobby", "--mine"])).len(),
        2,
        "nothing was released"
    );
}

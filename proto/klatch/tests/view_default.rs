//! A member returns its delivery view to the default (#2781).
mod common;

use common::*;

#[test]
fn view_default_clears_a_chosen_view_and_view_says_which_it_is() {
    let h = Home::new();
    h.ok("alice", &["join", "lobby"]);
    assert!(h.ok("alice", &["view"]).contains("view: default"));
    h.ok("alice", &["view", "scope"]);
    assert!(h.ok("alice", &["view"]).contains("view: scope"));
    h.ok("alice", &["view", "default"]);
    assert!(h.ok("alice", &["view"]).contains("view: default"));
}

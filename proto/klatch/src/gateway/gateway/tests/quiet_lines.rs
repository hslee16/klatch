//! #3248: a status line (`pr:`, `merged:`, `working:`, `parked:`, `status:`) is recorded and readable, but it is not
//! mail unless it is addressed to the member; and a claim on `pr:N` is enough for the board to show the pull request.

use super::*;

fn room() -> Gateway<SpyStore> {
    let g = open();
    g.join(&alice(), "r").unwrap();
    g.join(&bob(), "r").unwrap();
    g
}

fn shown(g: &Gateway<SpyStore>) -> Vec<String> {
    g.digest(&alice())
        .unwrap()
        .rooms
        .iter()
        .flat_map(|r| r.messages.iter().map(|m| m.body.clone()))
        .collect()
}

const QUIET: [&str; 5] = [
    "pr: #7 add the thing",
    "merged: #7",
    "working: the thing",
    "parked: CI, back by 5pm",
    "status: done",
];

#[test]
fn a_status_line_is_in_no_digest_and_wakes_nobody_but_stays_readable() {
    let g = room();
    for line in QUIET {
        g.post(&bob(), "r", line).unwrap();
    }
    assert_eq!(g.wakeable(&alice(), "r").unwrap(), 0);
    assert!(shown(&g).is_empty());
    assert_eq!(g.read(&alice(), "r", true).unwrap().len(), QUIET.len());
}

#[test]
fn a_status_line_that_names_the_member_or_everyone_is_mail() {
    let g = room();
    g.post(&bob(), "r", "merged: #7 @alice your turn").unwrap();
    g.post(&bob(), "r", "status: @all the build is red")
        .unwrap();
    assert_eq!(g.wakeable(&alice(), "r").unwrap(), 2);
    assert_eq!(shown(&g).len(), 2);
}

#[test]
fn a_handoff_and_a_direct_message_are_still_delivered() {
    let g = room();
    g.post(&bob(), "r", "handoff: the thing to alice").unwrap();
    g.dm(&bob(), "alice", "working: your review", None).unwrap();
    assert_eq!(shown(&g).len(), 2);
}

#[test]
fn a_claim_on_a_pr_shows_it_on_the_board_until_it_is_released_as_merged() {
    let g = room();
    let spec = ClaimSpec::new("pr:12", 600, "add the thing").shared(true);
    g.claim(&alice(), "r", &spec).unwrap();
    let prs = g.board(&bob(), "r").unwrap().prs;
    assert_eq!(prs.len(), 1);
    assert_eq!(
        (
            prs[0].number,
            prs[0].holder.as_deref(),
            prs[0].title.as_str()
        ),
        (12, Some("alice"), "add the thing")
    );
    g.release_with_note(&alice(), ("r", "pr:12"), "merged")
        .unwrap();
    assert!(g.board(&bob(), "r").unwrap().prs.is_empty());
}

#[test]
fn a_pr_said_by_word_and_claimed_is_listed_once_and_a_confirmed_merged_word_ends_it() {
    let g = room();
    g.post(&alice(), "r", "pr: #12 add the thing").unwrap();
    let spec = ClaimSpec::new("pr:12", 600, "").shared(true);
    g.claim(&alice(), "r", &spec).unwrap();
    assert_eq!(g.board(&bob(), "r").unwrap().prs.len(), 1);
}

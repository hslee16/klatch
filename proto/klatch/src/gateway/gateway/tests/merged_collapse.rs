//! #2845: a pull request whose opener or claimer said it was merged (a claim nobody confirmed, #2034) is shown as
//! "merged claimed by NAME, not confirmed" for the first day. After that the board collapses it into one counting line
//! and `board --all` still lists it. The claim stays a record: nothing is stored and no one confirms anything.

use super::*;
use crate::domain::{render_board, render_board_all};

const DAY: i64 = 86_400;
const COLLAPSED: &str = "merged PRs collapsed (board --all lists them)";

fn world() -> (Gateway<SpyStore>, std::rc::Rc<std::cell::Cell<i64>>) {
    let (g, t) = timed();
    for who in [alice(), bob()] {
        g.join(&who, "r").unwrap();
    }
    (g, t)
}

fn board(g: &Gateway<SpyStore>, t: &std::cell::Cell<i64>) -> (String, String) {
    let b = g.board(&bob(), "r").unwrap();
    (render_board(&b, t.get()), render_board_all(&b, t.get()))
}

#[test]
fn a_pr_claimed_merged_two_days_ago_is_collapsed_and_board_all_still_lists_it() {
    let (g, t) = world();
    g.post(&alice(), "r", "pr: #7 add the thing").unwrap();
    g.post(&alice(), "r", "merged: #7").unwrap();
    t.set(t.get() + 2 * DAY);
    let (short, all) = board(&g, &t);
    assert!(short.contains(&format!("1 {COLLAPSED}")), "{short}");
    assert!(!short.contains("#7"), "{short}");
    assert!(all.contains("#7 ("), "{all}");
    assert!(
        all.contains("merged claimed by alice, not confirmed"),
        "{all}"
    );
    assert!(!all.contains(COLLAPSED), "{all}");
}

#[test]
fn a_pr_claimed_merged_an_hour_ago_still_shows_its_claim_line() {
    let (g, t) = world();
    g.post(&alice(), "r", "pr: #7 add the thing").unwrap();
    g.post(&bob(), "r", "merged: #7").unwrap();
    t.set(t.get() + 3_600);
    let (short, all) = board(&g, &t);
    assert!(short.contains("#7 ("), "{short}");
    assert!(
        short.contains("merged claimed by bob, not confirmed"),
        "{short}"
    );
    assert!(!short.contains(COLLAPSED), "{short}");
    assert_eq!(short, all);
}

#[test]
fn the_age_counts_from_the_claim_not_from_the_open_and_other_prs_stay_listed() {
    let (g, t) = world();
    g.post(&alice(), "r", "pr: #7 old").unwrap();
    g.post(&alice(), "r", "pr: #8 other").unwrap();
    t.set(t.get() + 3 * DAY);
    g.post(&alice(), "r", "merged: #7").unwrap();
    let (short, _) = board(&g, &t);
    assert!(short.contains("#7 ("), "claimed just now: {short}");
    t.set(t.get() + DAY + 1);
    let (short, _) = board(&g, &t);
    assert!(!short.contains("#7"), "{short}");
    assert!(short.contains("#8 ("), "{short}");
    assert!(short.contains(&format!("1 {COLLAPSED}")), "{short}");
}

#[test]
fn a_merged_release_note_collapses_the_same_way() {
    let (g, t) = world();
    g.post(&alice(), "r", "pr: #7 add the thing").unwrap();
    g.claim(&bob(), "r", &ClaimSpec::new("pr:7", 600, "").shared(true))
        .unwrap();
    g.release_with_note(&bob(), ("r", "pr:7"), "merged")
        .unwrap();
    t.set(t.get() + 2 * DAY);
    let (short, all) = board(&g, &t);
    assert!(short.contains(&format!("1 {COLLAPSED}")), "{short}");
    assert!(
        all.contains("merged claimed by bob, not confirmed"),
        "{all}"
    );
}

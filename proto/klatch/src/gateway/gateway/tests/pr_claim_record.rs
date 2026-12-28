//! #3248: a claim on `pr:N` is remembered, so the pull request stays on the board after the claim lapses or is released
//! without a confirmed merged note, as it would after a `pr:` line.

use super::*;

type Clock = std::rc::Rc<std::cell::Cell<i64>>;

fn room() -> (Gateway<SpyStore>, Clock) {
    let (g, t) = timed();
    g.join(&alice(), "r").unwrap();
    g.join(&bob(), "r").unwrap();
    (g, t)
}

fn claim(g: &Gateway<SpyStore>, who: &Principal, path: &str, title: &str) {
    let spec = ClaimSpec::new(path, 600, title).shared(true);
    g.claim(who, "r", &spec).unwrap();
}

fn prs(g: &Gateway<SpyStore>) -> Vec<(u64, String, String, Option<String>)> {
    g.board(&bob(), "r")
        .unwrap()
        .prs
        .into_iter()
        .map(|p| (p.number, p.opener, p.title, p.holder))
        .collect()
}

fn unheld(number: u64, title: &str) -> (u64, String, String, Option<String>) {
    (number, "alice".into(), title.into(), None)
}

#[test]
fn a_pr_claim_that_lapses_leaves_the_pr_on_the_board_with_no_holder() {
    let (g, t) = room();
    claim(&g, &alice(), "pr:12", "add the thing");
    t.set(t.get() + 601);
    assert_eq!(prs(&g), [unheld(12, "add the thing")]);
}

#[test]
fn a_pr_claim_released_without_a_note_leaves_the_pr_on_the_board() {
    let (g, _) = room();
    claim(&g, &alice(), "pr:12", "add the thing");
    g.release(&alice(), "r", "pr:12").unwrap();
    assert_eq!(prs(&g), [unheld(12, "add the thing")]);
}

#[test]
fn a_second_claimant_holds_the_pr_and_the_first_stays_its_opener() {
    let (g, _) = room();
    claim(&g, &alice(), "pr:12", "add the thing");
    g.release(&alice(), "r", "pr:12").unwrap();
    claim(&g, &bob(), "pr:12", "review it");
    assert_eq!(
        prs(&g),
        [(12, "alice".into(), "review it".into(), Some("bob".into()))]
    );
}

#[test]
fn a_plain_members_merged_note_keeps_the_pr_as_a_claim_and_the_humans_ends_it() {
    let (g, t) = room();
    claim(&g, &alice(), "pr:12", "add the thing");
    g.release_with_note(&alice(), ("r", "pr:12"), "merged")
        .unwrap();
    let board = g.board(&bob(), "r").unwrap();
    assert_eq!(board.prs[0].merged_claim.as_deref(), Some("alice"));
    t.set(t.get() + 1);
    claim(&g, &admin(), "pr:12", "");
    g.release_with_note(&admin(), ("r", "pr:12"), "merged")
        .unwrap();
    assert!(prs(&g).is_empty());
}

#[test]
fn a_merged_word_from_the_human_ends_a_pr_known_only_from_its_claim() {
    let (g, t) = room();
    claim(&g, &alice(), "pr:12", "add the thing");
    t.set(t.get() + 601);
    g.post(&admin(), "r", "merged: #12").unwrap();
    assert!(prs(&g).is_empty());
}

#[test]
fn a_claim_on_anything_else_records_no_pr() {
    let (g, _) = room();
    for path in ["ticket:12", "pr:x", "src/a.rs"] {
        claim(&g, &alice(), path, "");
        g.release(&alice(), "r", path).unwrap();
    }
    assert!(prs(&g).is_empty());
}

/// #3285: a claim may be a review, so a pull request known only from claims is not said to be opened by the claimant.
#[test]
fn a_pr_known_only_from_a_claim_says_who_claimed_it_and_not_who_opened_it() {
    let (g, t) = room();
    claim(&g, &alice(), "pr:12", "review it");
    t.set(t.get() + 601);
    let pr = g.board(&bob(), "r").unwrap().prs.remove(0);
    for text in [pr.line(t.get()), pr.obligation(t.get())] {
        assert!(text.contains("first claimed by alice"), "{text}");
        assert!(!text.contains("opened by"), "{text}");
    }
}

#[test]
fn a_pr_line_keeps_its_opener_when_another_member_claims_it_to_review() {
    let (g, t) = room();
    g.post(&alice(), "r", "pr: #12 add the thing").unwrap();
    claim(&g, &bob(), "pr:12", "review it");
    g.release(&bob(), "r", "pr:12").unwrap();
    let pr = g.board(&bob(), "r").unwrap().prs.remove(0);
    assert!(pr.line(t.get()).contains("opened by alice"), "{pr:?}");
}

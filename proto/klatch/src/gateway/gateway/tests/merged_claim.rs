//! #2034 (DESIGN items 84 and 184): a `merged: #N` word ends a pull request only from an integrator, the human or a
//! credentialed member. From anyone else it is a claim: the PR stays in open PRs and in the queue and the board says
//! "merged claimed by NAME, not confirmed" until a confirming word follows. A credentialed member's word confirms only
//! when that message itself was posted with the credential (#2338): the typed name alone is not the member.

use super::*;
use crate::domain::QueueState;

const MARK: &str = "merged claimed by";

fn ivy() -> Principal {
    Principal::unattributed("ivy")
}

/// carol as the holder of her credential: what she posts is attributed `Verified` (#2338).
fn carol() -> Principal {
    Principal::verified("carol")
}

fn spec(member: &str) -> CredentialSpec<'_> {
    CredentialSpec {
        member,
        clearance: "internal",
        ttl: 600,
        max_life: None,
        parent: None,
    }
}

/// alice and bob are plain, ivy is the integrator, carol holds a live credential, PR 7 is open and enqueued.
fn world() -> Gateway<SpyStore> {
    timed_world().0
}

/// `world` with its clock, which starts at 1000.
fn timed_world() -> (Gateway<SpyStore>, std::rc::Rc<std::cell::Cell<i64>>) {
    let (g, t) = timed();
    for who in [alice(), bob(), ivy(), carol()] {
        g.join(&who, "r").unwrap();
    }
    g.admin_set_integrator(&admin(), "ivy", true).unwrap();
    g.admin_issue_credential(&admin(), &spec("carol")).unwrap();
    g.post(&alice(), "r", "pr: #7 add the thing").unwrap();
    g.post(&alice(), "r", "ready: #7").unwrap();
    (g, t)
}

fn text(g: &Gateway<SpyStore>) -> String {
    crate::domain::render_board(&g.board(&bob(), "r").unwrap(), 1_000)
}

fn prs(g: &Gateway<SpyStore>) -> usize {
    g.board(&bob(), "r").unwrap().prs.len()
}

fn state(g: &Gateway<SpyStore>) -> Option<QueueState> {
    g.board(&bob(), "r").unwrap().queue.first().map(|e| e.state)
}

#[test]
fn a_merged_word_from_a_plain_member_is_a_claim_that_keeps_the_pr_open_and_queued() {
    let g = world();
    g.post(&bob(), "r", "merged: #7").unwrap();
    assert_eq!(prs(&g), 1);
    assert_eq!(state(&g), Some(QueueState::Waiting));
    let t = text(&g);
    assert_eq!(
        t.matches("merged claimed by bob, not confirmed").count(),
        2,
        "{t}"
    );
    assert!(t.contains("prs:\n  #7 ("), "{t}");
    assert!(t.contains("1. #7 waiting"), "{t}");
}

#[test]
fn a_confirming_word_from_the_integrator_the_human_or_a_credentialed_member_ends_the_claim() {
    for confirmer in [ivy(), admin(), carol()] {
        let g = world();
        g.post(&bob(), "r", "merged: #7").unwrap();
        assert_eq!(prs(&g), 1);
        g.post(&confirmer, "r", "merged: #7").unwrap();
        assert_eq!(prs(&g), 0, "{}", confirmer.member);
        assert_eq!(state(&g), Some(QueueState::Merged), "{}", confirmer.member);
        assert!(!text(&g).contains(MARK), "{}", text(&g));
    }
}

#[test]
fn a_merged_word_from_the_integrator_the_human_or_a_credentialed_member_confirms_at_once() {
    for confirmer in [ivy(), admin(), carol()] {
        let g = world();
        g.post(&confirmer, "r", "merged: #7").unwrap();
        assert_eq!(prs(&g), 0, "{}", confirmer.member);
        assert_eq!(state(&g), Some(QueueState::Merged), "{}", confirmer.member);
    }
}

#[test]
fn a_credentialed_members_word_moves_no_other_queue_state_that_only_the_integrator_moves() {
    let g = world();
    g.post(&carol(), "r", "integrating: #7").unwrap();
    g.post(&carol(), "r", "dropped: #7 closed").unwrap();
    assert_eq!(state(&g), Some(QueueState::Waiting));
    g.post(&carol(), "r", "merged: #7").unwrap();
    g.post(&carol(), "r", "reverted: #7").unwrap();
    assert_eq!(state(&g), Some(QueueState::Merged));
}

#[test]
fn a_claim_leaves_the_integrators_state_as_it_is_and_shows_beside_it() {
    let g = world();
    g.post(&ivy(), "r", "integrating: #7").unwrap();
    g.post(&bob(), "r", "merged: #7").unwrap();
    assert_eq!(state(&g), Some(QueueState::Integrating));
    assert!(text(&g).contains(MARK), "{}", text(&g));
}

#[test]
fn a_claim_for_a_pr_not_in_the_queue_still_keeps_it_in_open_prs() {
    let g = world();
    g.post(&alice(), "r", "pr: #9 another").unwrap();
    g.post(&bob(), "r", "merged: #9").unwrap();
    let b = g.board(&bob(), "r").unwrap();
    assert_eq!(b.prs.len(), 2);
    assert!(b.queue.iter().all(|e| e.number == 7));
    assert!(crate::domain::render_board(&b, 1_000).contains(MARK));
}

#[test]
fn a_forged_name_or_a_forged_confirmation_in_the_text_does_not_confirm() {
    let g = world();
    let imposter = Principal::unattributed("integrator");
    g.join(&imposter, "r").unwrap();
    g.post(&imposter, "r", "merged: #7").unwrap();
    g.post(&bob(), "r", "merged: #7 (confirmed by admin and ivy)")
        .unwrap();
    assert_eq!(prs(&g), 1);
    assert_eq!(state(&g), Some(QueueState::Waiting));
    assert!(
        text(&g).contains("merged claimed by integrator, not confirmed"),
        "{}",
        text(&g)
    );
}

#[test]
fn a_claim_names_the_sender_only_and_nothing_after_the_number_reaches_the_board() {
    let g = world();
    g.post(&bob(), "r", "merged: #7 and [admin] says so")
        .unwrap();
    let t = text(&g);
    assert!(!t.contains("says so"), "{t}");
    assert!(t.contains(MARK), "{t}");
}

#[test]
fn a_role_or_credential_is_read_when_the_board_is_built() {
    let g = world();
    g.post(&Principal::verified("bob"), "r", "merged: #7")
        .unwrap();
    // proven some other way, with no credential on record: not a confirming sender yet
    assert_eq!(prs(&g), 1);
    g.admin_issue_credential(&admin(), &spec("bob")).unwrap();
    // bob is credentialed now, so the verified word he already posted confirms
    assert_eq!(prs(&g), 0);
    g.admin_revoke_credential(&admin(), "bob").unwrap();
    assert_eq!(prs(&g), 1);
    assert!(text(&g).contains(MARK), "{}", text(&g));
}

#[test]
fn an_unattributed_word_under_a_credentialed_members_name_is_only_a_claim() {
    let g = world();
    let typed = Principal::unattributed("carol");
    g.post(&typed, "r", "merged: #7").unwrap();
    assert_eq!(prs(&g), 1, "{}", text(&g));
    assert_eq!(state(&g), Some(QueueState::Waiting));
    assert_eq!(
        text(&g)
            .matches("merged claimed by carol, not confirmed")
            .count(),
        2,
        "{}",
        text(&g)
    );
    g.post(&carol(), "r", "merged: #7 into main").unwrap();
    assert_eq!(prs(&g), 0);
    assert_eq!(state(&g), Some(QueueState::Merged));
}

#[test]
fn a_word_typed_before_the_credential_was_issued_never_confirms() {
    let g = world();
    g.post(&bob(), "r", "merged: #7").unwrap();
    g.admin_issue_credential(&admin(), &spec("bob")).unwrap();
    assert_eq!(prs(&g), 1);
    assert_eq!(state(&g), Some(QueueState::Waiting));
}

#[test]
fn a_member_with_only_a_session_record_is_not_enough() {
    let g = world();
    g.note_session(&bob(), "sess-bob-1").unwrap();
    g.post(&bob(), "r", "merged: #7").unwrap();
    assert_eq!(prs(&g), 1);
    assert!(text(&g).contains(MARK), "{}", text(&g));
}

#[test]
fn a_reopened_pr_starts_without_the_old_claim() {
    let g = world();
    g.post(&bob(), "r", "merged: #7").unwrap();
    g.post(&ivy(), "r", "merged: #7").unwrap();
    g.post(&alice(), "r", "pr: #7 again").unwrap();
    assert_eq!(prs(&g), 1);
    assert!(!text(&g).contains(MARK), "{}", text(&g));
}

#[test]
fn the_digest_still_lists_a_claimed_pr_as_unowned() {
    let g = world();
    g.post(&bob(), "r", "merged: #7").unwrap();
    let d = g.digest_with(&alice(), true).unwrap();
    assert!(
        d.rooms
            .iter()
            .any(|r| r.unowned_prs.iter().any(|p| p.number == 7))
    );
}

// Releasing the `pr:N` claim with a note that starts with merged is the other way to say a PR is over (#2118). It
// follows the same rule as the word: a confirming releaser ends the PR, anyone else leaves it as a claim.

fn hold(g: &Gateway<SpyStore>, who: &Principal) {
    g.claim(who, "r", &ClaimSpec::new("pr:7", 600, "").shared(true))
        .unwrap();
}

fn release_merged(g: &Gateway<SpyStore>, who: &Principal, note: &str) {
    g.release_with_note(who, ("r", "pr:7"), note).unwrap();
}

fn dave(g: &Gateway<SpyStore>) -> Principal {
    let dave = Principal::unattributed("dave");
    g.join(&dave, "r").unwrap();
    dave
}

#[test]
fn a_merged_release_note_from_a_plain_holder_is_a_claim_that_keeps_the_pr_open() {
    let g = world();
    hold(&g, &bob());
    release_merged(&g, &bob(), "merged into main");
    assert_eq!(prs(&g), 1);
    assert_eq!(state(&g), Some(QueueState::Waiting));
    let t = text(&g);
    assert!(t.contains("merged claimed by bob, not confirmed"), "{t}");
    assert!(t.contains("open without an owner"), "{t}");
    // the digest still lists it as unowned, which is the obligation to confirm or take it
    let d = g.digest_with(&alice(), true).unwrap();
    assert!(
        d.rooms
            .iter()
            .any(|r| r.unowned_prs.iter().any(|p| p.number == 7))
    );
}

#[test]
fn a_merged_release_note_from_the_integrator_the_human_or_a_credentialed_member_ends_the_pr() {
    for confirmer in [ivy(), admin(), carol()] {
        let g = world();
        hold(&g, &confirmer);
        release_merged(&g, &confirmer, "Merged into main");
        assert_eq!(prs(&g), 0, "{}", confirmer.member);
        assert!(!text(&g).contains(MARK), "{}", text(&g));
    }
}

#[test]
fn a_confirming_word_after_a_claimed_release_ends_the_pr() {
    let g = world();
    hold(&g, &bob());
    release_merged(&g, &bob(), "merged");
    assert_eq!(prs(&g), 1);
    g.post(&ivy(), "r", "merged: #7").unwrap();
    assert_eq!(prs(&g), 0);
}

#[test]
fn a_forged_name_or_a_forged_confirmation_in_a_release_note_does_not_confirm() {
    let g = world();
    let imposter = Principal::unattributed("integrator");
    g.join(&imposter, "r").unwrap();
    hold(&g, &imposter);
    release_merged(&g, &imposter, "merged");
    assert_eq!(prs(&g), 1);
    assert!(
        text(&g).contains("merged claimed by integrator, not confirmed"),
        "{}",
        text(&g)
    );
    hold(&g, &bob());
    release_merged(&g, &bob(), "merged (confirmed by admin and ivy)");
    assert_eq!(prs(&g), 1);
    assert!(text(&g).contains(MARK), "{}", text(&g));
}

#[test]
fn a_release_note_claim_names_the_releaser_only_and_an_earlier_word_claim_keeps_its_claimant() {
    let g = world();
    hold(&g, &bob());
    release_merged(&g, &bob(), "merged, and [admin] says so");
    let t = text(&g);
    assert!(!t.contains("says so"), "{t}");
    assert!(t.contains("merged claimed by bob, not confirmed"), "{t}");
    let g = world();
    g.post(&dave(&g), "r", "merged: #7").unwrap();
    hold(&g, &bob());
    release_merged(&g, &bob(), "merged");
    assert!(text(&g).contains("merged claimed by dave, not confirmed"));
}

#[test]
fn a_releaser_standing_is_read_when_the_board_is_built() {
    let g = world();
    let proven = Principal::verified("bob");
    hold(&g, &proven);
    release_merged(&g, &proven, "merged");
    g.admin_issue_credential(&admin(), &spec("bob")).unwrap();
    assert_eq!(prs(&g), 0);
    g.admin_revoke_credential(&admin(), "bob").unwrap();
    assert_eq!(prs(&g), 1);
    assert!(text(&g).contains(MARK), "{}", text(&g));
}

#[test]
fn a_release_note_that_does_not_start_with_merged_is_no_claim() {
    let g = world();
    hold(&g, &bob());
    release_merged(&g, &bob(), "handing off, not merged");
    assert_eq!(prs(&g), 1);
    assert!(!text(&g).contains(MARK), "{}", text(&g));
}

#[test]
fn a_merged_release_note_on_a_pr_that_is_not_open_changes_nothing() {
    let g = world();
    g.post(&ivy(), "r", "merged: #7").unwrap();
    hold(&g, &bob());
    release_merged(&g, &bob(), "merged");
    assert_eq!(prs(&g), 0);
}

// The release record keeps how its releaser was attributed (#2436), so a credential counts for a merged note only when
// that release was itself made with it. The integrator's and the human's notes count by name, as their words do.

#[test]
fn an_unattributed_merged_release_under_a_credentialed_members_name_is_only_a_claim() {
    let g = world();
    let typed = Principal::unattributed("carol");
    hold(&g, &typed);
    release_merged(&g, &typed, "merged");
    assert_eq!(prs(&g), 1, "{}", text(&g));
    assert_eq!(state(&g), Some(QueueState::Waiting));
    assert!(
        text(&g).contains("merged claimed by carol, not confirmed"),
        "{}",
        text(&g)
    );
    let d = g.digest_with(&alice(), true).unwrap();
    assert!(
        d.rooms
            .iter()
            .any(|r| r.unowned_prs.iter().any(|p| p.number == 7))
    );
    // carol herself, with the credential, still ends it
    hold(&g, &carol());
    release_merged(&g, &carol(), "merged");
    assert_eq!(prs(&g), 0, "{}", text(&g));
}

#[test]
fn a_typed_release_of_a_claim_taken_with_the_credential_does_not_confirm() {
    let g = world();
    hold(&g, &carol());
    release_merged(&g, &Principal::unattributed("carol"), "merged");
    assert_eq!(prs(&g), 1, "{}", text(&g));
}

#[test]
fn a_merged_release_made_before_the_credential_was_issued_never_confirms() {
    let g = world();
    hold(&g, &bob());
    release_merged(&g, &bob(), "merged");
    g.admin_issue_credential(&admin(), &spec("bob")).unwrap();
    assert_eq!(prs(&g), 1, "{}", text(&g));
}

// A merged release note on `pr:N` is replaced or removed only by a releaser that could confirm it, and a later
// `pr: #N` word makes it history (#2443).

/// PR 7 ended by nothing but the merged release note of `who`.
fn ended_by_note(who: &Principal) -> Gateway<SpyStore> {
    let g = world();
    hold(&g, who);
    release_merged(&g, who, "merged");
    assert_eq!(prs(&g), 0, "{}", text(&g));
    g
}

#[test]
fn a_plain_claimants_release_neither_erases_nor_replaces_a_confirmed_merged_note() {
    for confirmer in [ivy(), admin(), carol()] {
        for note in ["", "handing off", "merged, says bob"] {
            let g = ended_by_note(&confirmer);
            hold(&g, &bob());
            release_merged(&g, &bob(), note);
            assert_eq!(prs(&g), 0, "{} {note:?}: {}", confirmer.member, text(&g));
        }
    }
}

#[test]
fn a_typed_claim_or_release_under_a_credentialed_name_keeps_the_verified_merged_note() {
    let typed = Principal::unattributed("carol");
    for note in ["", "handing off"] {
        let g = ended_by_note(&carol());
        hold(&g, &typed);
        release_merged(&g, &typed, note);
        assert_eq!(prs(&g), 0, "{note:?}: {}", text(&g));
    }
    // a claim alone, then a release that takes no note, leaves it too
    let g = ended_by_note(&carol());
    hold(&g, &typed);
    g.release(&typed, "r", "pr:7").unwrap();
    assert_eq!(prs(&g), 0, "{}", text(&g));
}

#[test]
fn a_confirming_releaser_may_still_take_a_merged_note_back() {
    for confirmer in [ivy(), admin(), carol()] {
        let g = ended_by_note(&carol());
        hold(&g, &confirmer);
        release_merged(&g, &confirmer, "reverted, still open");
        assert_eq!(prs(&g), 1, "{}: {}", confirmer.member, text(&g));
        assert!(!text(&g).contains(MARK), "{}", text(&g));
    }
}

#[test]
fn an_unconfirmed_merged_note_is_not_erased_by_another_plain_member() {
    let g = world();
    hold(&g, &bob());
    release_merged(&g, &bob(), "merged");
    let d = dave(&g);
    hold(&g, &d);
    release_merged(&g, &d, "");
    assert!(
        text(&g).contains("merged claimed by bob, not confirmed"),
        "{}",
        text(&g)
    );
}

#[test]
fn a_new_pr_word_after_the_merged_note_opens_the_pr_again_without_the_old_claim() {
    for who in [bob(), carol()] {
        let (g, t) = timed_world();
        hold(&g, &who);
        release_merged(&g, &who, "merged");
        t.set(1_001);
        g.post(&alice(), "r", "pr: #7 again").unwrap();
        assert_eq!(prs(&g), 1, "{}: {}", who.member, text(&g));
        assert!(!text(&g).contains(MARK), "{}", text(&g));
        // a handoff on the reopened PR does not bring the old note back to life
        t.set(1_002);
        hold(&g, &bob());
        release_merged(&g, &bob(), "handing off");
        assert_eq!(prs(&g), 1, "{}: {}", who.member, text(&g));
        // and it ends again the same way
        t.set(1_003);
        hold(&g, &ivy());
        release_merged(&g, &ivy(), "merged");
        assert_eq!(prs(&g), 0, "{}: {}", who.member, text(&g));
    }
}

#[test]
fn a_pr_word_for_another_pr_does_not_open_a_noted_one_again() {
    let (g, t) = timed_world();
    hold(&g, &ivy());
    release_merged(&g, &ivy(), "merged");
    t.set(1_001);
    g.post(&alice(), "r", "pr: #77 other").unwrap();
    assert_eq!(prs(&g), 1, "{}", text(&g));
}

#[test]
fn a_merged_note_older_than_the_reopening_word_may_be_replaced_by_anyone() {
    let (g, t) = timed_world();
    hold(&g, &carol());
    release_merged(&g, &carol(), "merged");
    t.set(1_001);
    g.post(&alice(), "r", "pr: #7 again").unwrap();
    hold(&g, &bob());
    release_merged(&g, &bob(), "merged");
    assert_eq!(prs(&g), 1, "{}", text(&g));
    assert!(
        text(&g).contains("merged claimed by bob, not confirmed"),
        "{}",
        text(&g)
    );
}

/// ivy as the holder of a credential issued to the integrator name (#2437).
fn credentialed_ivy_world() -> Gateway<SpyStore> {
    let g = world();
    g.admin_issue_credential(&admin(), &spec("ivy")).unwrap();
    g
}

#[test]
fn a_typed_integrator_word_under_a_credentialed_integrator_name_does_not_count() {
    let g = credentialed_ivy_world();
    g.post(&ivy(), "r", "integrating: #7").unwrap();
    assert_eq!(state(&g), Some(QueueState::Waiting));
    g.post(&ivy(), "r", "halted: main red after #7").unwrap();
    assert!(g.board(&bob(), "r").unwrap().halt.is_none());
    g.post(&ivy(), "r", "merged: #7").unwrap();
    assert_eq!(prs(&g), 1, "{}", text(&g));
    assert_eq!(state(&g), Some(QueueState::Waiting));
}

#[test]
fn an_integrator_word_posted_with_the_credential_counts() {
    let g = credentialed_ivy_world();
    let verified = Principal::verified("ivy");
    g.post(&verified, "r", "integrating: #7").unwrap();
    assert_eq!(state(&g), Some(QueueState::Integrating));
    g.post(&verified, "r", "halted: main red after #7").unwrap();
    assert!(g.board(&bob(), "r").unwrap().halt.is_some());
    g.post(&verified, "r", "merged: #7").unwrap();
    assert_eq!(prs(&g), 0, "{}", text(&g));
}

#[test]
fn a_typed_integrator_merged_release_note_under_a_credentialed_name_does_not_end_the_pr() {
    let (g, _t) = timed_world();
    g.admin_issue_credential(&admin(), &spec("ivy")).unwrap();
    hold(&g, &ivy());
    release_merged(&g, &ivy(), "merged");
    assert_eq!(prs(&g), 1, "{}", text(&g));
}

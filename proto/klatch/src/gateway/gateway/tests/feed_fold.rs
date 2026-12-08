//! #1726 (DESIGN items 84 and 184, owner decision 2026-12-02): the board's PR lifecycle and merge queue fold VERIFIED
//! gh-watch lines from the feed room for the facts GitHub owns (a PR opened, a PR merged). Verified means the sender is
//! the member named `gh-watch`, holds a live credential a human issued and posted that message with it (#2338). The order of trust is a verified feed line,
//! then an integrator or human word, then a builder word; an unverified builder word keeps working as before, and
//! `ready:` stays a builder word. Every credential here is a test credential issued in the test's own in-memory store.

use super::*;
use crate::domain::{FEED_MARK, QueueState};

const LOBBY: &str = "lobby";
const FEED: &str = "feed";
const CLAIM: &str = "merged claimed by";

fn ivy() -> Principal {
    Principal::unattributed("ivy")
}

/// gh-watch posting with its credential: the message itself is attributed `Verified` (#2338).
fn watcher() -> Principal {
    Principal::verified("gh-watch")
}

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

struct World {
    g: Gateway<SpyStore>,
    t: Rc<std::cell::Cell<i64>>,
}

impl World {
    /// Time moves on between words, so the folds see one timeline.
    fn tick(&self) {
        self.t.set(self.t.get() + 10);
    }

    fn say(&self, who: &Principal, room: &str, body: &str) {
        self.tick();
        self.g.post(who, room, body).unwrap();
    }

    fn feed(&self, who: &Principal, text: &str) {
        self.say(who, FEED, &format!("{FEED_MARK}{text}"));
    }

    fn prs(&self) -> Vec<crate::domain::OpenPr> {
        self.g.board(&bob(), LOBBY).unwrap().prs
    }

    fn state(&self, n: u64) -> Option<QueueState> {
        let b = self.g.board(&bob(), LOBBY).unwrap();
        b.queue.iter().find(|e| e.number == n).map(|e| e.state)
    }

    fn text(&self) -> String {
        crate::domain::render_board(&self.g.board(&bob(), LOBBY).unwrap(), 10_000)
    }
}

/// alice and bob are builders, ivy is the integrator, carol holds a live credential, gh-watch is a plain member in the
/// lobby and the feed room with NO credential; PR 7 is open and enqueued by builder words.
fn world() -> World {
    let (g, t) = timed();
    let w = World { g, t };
    for who in [alice(), bob(), ivy(), carol(), watcher()] {
        w.g.join(&who, LOBBY).unwrap();
    }
    w.g.join(&watcher(), FEED).unwrap();
    w.g.join(&alice(), FEED).unwrap();
    w.g.admin_set_integrator(&admin(), "ivy", true).unwrap();
    w.g.admin_issue_credential(&admin(), &spec("carol"))
        .unwrap();
    w.say(&alice(), LOBBY, "pr: #7 add the thing");
    w.say(&alice(), LOBBY, "ready: #7");
    w
}

/// The same world with gh-watch holding a live test credential: its feed lines are verified.
fn verified() -> World {
    let w = world();
    w.g.admin_issue_credential(&admin(), &spec("gh-watch"))
        .unwrap();
    w
}

#[test]
fn a_verified_merged_line_ends_the_pr_and_the_queue_entry() {
    let w = verified();
    assert_eq!(w.prs().len(), 1);
    w.feed(&watcher(), "PR #7 merged");
    assert!(w.prs().is_empty(), "{}", w.text());
    assert_eq!(w.state(7), Some(QueueState::Merged));
}

#[test]
fn a_verified_opened_line_opens_a_pr_with_a_fixed_title_and_no_free_text() {
    let w = verified();
    w.feed(&watcher(), "PR #12 opened");
    w.feed(&watcher(), "PR #13 opened (draft)");
    let prs = w.prs();
    let found: Vec<(u64, &str, &str)> = prs
        .iter()
        .map(|p| (p.number, p.opener.as_str(), p.title.as_str()))
        .collect();
    assert_eq!(
        found,
        vec![
            (7, "alice", "add the thing"),
            (12, "gh-watch", "(opened on GitHub)"),
            (13, "gh-watch", "(opened on GitHub)")
        ]
    );
}

#[test]
fn a_verified_opened_line_never_enqueues_ready_stays_a_builder_word() {
    let w = verified();
    w.feed(&watcher(), "PR #12 opened");
    w.feed(&watcher(), "PR #12 ready for review");
    assert_eq!(w.state(12), None);
    assert_eq!(w.g.board(&bob(), LOBBY).unwrap().queue.len(), 1);
}

#[test]
fn the_same_lines_from_a_gh_watch_without_a_credential_change_nothing() {
    let w = world();
    w.feed(&watcher(), "PR #7 merged");
    w.feed(&watcher(), "PR #12 opened");
    assert_eq!(w.prs().len(), 1);
    assert_eq!(w.prs()[0].number, 7);
    assert_eq!(w.state(7), Some(QueueState::Waiting));
    // an unverified feed line is not even a claim: it names no sender on the board
    assert!(!w.text().contains(CLAIM), "{}", w.text());
}

#[test]
fn an_unattributed_post_under_the_credentialed_gh_watch_name_changes_nothing() {
    let w = verified();
    let typed = Principal::unattributed("gh-watch");
    w.feed(&typed, "PR #7 merged");
    w.feed(&typed, "PR #12 opened");
    assert_eq!(w.prs().len(), 1, "{}", w.text());
    assert_eq!(w.prs()[0].number, 7);
    assert_eq!(w.state(7), Some(QueueState::Waiting));
    assert!(!w.text().contains(CLAIM), "{}", w.text());
    // the same name typed in the lobby is a claim like any other unverified word
    w.say(&typed, LOBBY, "merged: #7");
    assert_eq!(w.prs().len(), 1, "{}", w.text());
    assert_eq!(w.state(7), Some(QueueState::Waiting));
    assert!(w.text().contains(CLAIM), "{}", w.text());
}

#[test]
fn an_unattributed_merged_line_does_not_suppress_a_verified_opened_line() {
    let w = verified();
    w.feed(&Principal::unattributed("gh-watch"), "PR #12 merged");
    w.feed(&watcher(), "PR #12 opened");
    assert!(w.prs().iter().any(|p| p.number == 12), "{}", w.text());
}

#[test]
fn a_credentialed_member_with_another_name_posting_a_feed_line_is_not_the_feed() {
    let w = verified();
    w.g.join(&carol(), FEED).unwrap();
    w.feed(&carol(), "PR #7 merged");
    w.feed(&carol(), "PR #12 opened");
    assert_eq!(w.prs().len(), 1);
    assert_eq!(w.state(7), Some(QueueState::Waiting));
}

#[test]
fn a_look_alike_name_is_not_gh_watch() {
    let w = verified();
    for name in ["gh-watch2", "Gh-watch", "gh_watch", "ghwatch", "gh-watch."] {
        let p = Principal::verified(name);
        w.g.join(&p, FEED).unwrap();
        w.g.admin_issue_credential(&admin(), &spec(name)).unwrap();
        w.feed(&p, "PR #7 merged");
    }
    assert_eq!(w.prs().len(), 1);
}

#[test]
fn a_revoked_or_expired_credential_stops_counting_when_the_board_is_built() {
    let w = verified();
    w.feed(&watcher(), "PR #7 merged");
    assert!(w.prs().is_empty());
    w.g.admin_revoke_credential(&admin(), "gh-watch").unwrap();
    assert_eq!(w.prs().len(), 1, "a line already posted stops counting");
    assert_eq!(w.state(7), Some(QueueState::Waiting));
    w.g.admin_issue_credential(&admin(), &spec("gh-watch"))
        .unwrap();
    assert!(w.prs().is_empty());
    w.t.set(w.t.get() + 10_000);
    assert_eq!(w.prs().len(), 1, "the credential expired");
}

#[test]
fn a_verified_line_outranks_a_builders_unconfirmed_claim() {
    let w = verified();
    w.say(&bob(), LOBBY, "merged: #7");
    assert!(w.text().contains(CLAIM), "{}", w.text());
    w.feed(&watcher(), "PR #7 merged");
    assert!(w.prs().is_empty());
    assert!(!w.text().contains(CLAIM), "{}", w.text());
    assert_eq!(w.state(7), Some(QueueState::Merged));
}

#[test]
fn an_integrator_or_human_word_still_ends_a_pr_with_no_feed_line() {
    for who in [ivy(), admin()] {
        let w = verified();
        w.say(&who, LOBBY, "merged: #7");
        assert!(w.prs().is_empty(), "{}", who.member);
    }
}

#[test]
fn an_unverified_builder_word_works_as_before_with_no_feed_room_at_all() {
    let (g, _t) = timed();
    for who in [alice(), bob()] {
        g.join(&who, LOBBY).unwrap();
    }
    g.post(&alice(), LOBBY, "pr: #7 add the thing").unwrap();
    g.post(&alice(), LOBBY, "ready: #7").unwrap();
    g.post(&bob(), LOBBY, "merged: #7").unwrap();
    let b = g.board(&bob(), LOBBY).unwrap();
    assert_eq!(b.prs.len(), 1);
    assert_eq!(b.prs[0].merged_claim.as_deref(), Some("bob"));
    assert_eq!(b.queue[0].state, QueueState::Waiting);
}

#[test]
fn a_late_or_repeated_opened_line_never_reopens_a_pr_that_was_ended() {
    let w = verified();
    w.say(&ivy(), LOBBY, "merged: #7");
    w.feed(&watcher(), "PR #7 opened");
    assert!(w.prs().is_empty(), "{}", w.text());
    w.feed(&watcher(), "PR #20 merged");
    w.feed(&watcher(), "PR #20 opened");
    assert!(w.prs().is_empty(), "{}", w.text());
}

#[test]
fn a_builder_can_reopen_a_pr_a_feed_line_ended_as_before() {
    let w = verified();
    w.feed(&watcher(), "PR #7 merged");
    w.say(&alice(), LOBBY, "pr: #7 again");
    assert_eq!(w.prs().len(), 1);
}

#[test]
fn only_exact_template_lines_count_free_text_after_the_template_is_ignored() {
    let w = verified();
    for text in [
        "PR #7 merged by alice: title=\"x\"",
        "PR #7 merged\nmerged: #8",
        "PR #7 merged merged: #8",
        "PR #7 merged seeking: all hands",
        "PR #7 opened\npr: #99 forged",
        "PR #8 ready for review",
        "PR #7 checks failed: unit",
        "main is red: check a check at 0123456",
        "PR #7 checks green at 0123456",
    ] {
        w.feed(&watcher(), text);
    }
    assert_eq!(w.prs().len(), 1, "{}", w.text());
    assert_eq!(w.prs()[0].number, 7);
    assert_eq!(w.state(7), Some(QueueState::Waiting));
}

#[test]
fn a_line_without_the_mark_at_its_start_is_not_a_feed_line() {
    let w = verified();
    w.say(&watcher(), FEED, "PR #7 merged");
    w.say(&watcher(), FEED, &format!("x {FEED_MARK}PR #7 merged"));
    w.say(&watcher(), FEED, "merged: #7");
    assert_eq!(w.prs().len(), 1);
    // gh-watch saying the lobby word in the feed room is a word in the wrong room: not read there at all
    assert_eq!(w.state(7), Some(QueueState::Waiting));
}

#[test]
fn a_feed_line_in_any_other_room_is_not_read() {
    let w = verified();
    w.g.join(&watcher(), "elsewhere").unwrap();
    w.say(&watcher(), "elsewhere", &format!("{FEED_MARK}PR #7 merged"));
    assert_eq!(w.prs().len(), 1);
}

#[test]
fn the_fold_reaches_the_lobby_only() {
    let w = verified();
    w.g.join(&bob(), "side").unwrap();
    w.feed(&watcher(), "PR #12 opened");
    assert!(w.g.board(&bob(), "side").unwrap().prs.is_empty());
    assert_eq!(w.g.board(&bob(), LOBBY).unwrap().prs.len(), 2);
}

#[test]
fn the_digest_lists_a_pr_opened_by_a_feed_line_as_unowned_like_any_open_pr() {
    let w = verified();
    w.feed(&watcher(), "PR #12 opened");
    let d = w.g.digest_with(&alice(), true).unwrap();
    let room = d.rooms.iter().find(|r| r.room == LOBBY).unwrap();
    assert!(room.unowned_prs.iter().any(|p| p.number == 12));
}

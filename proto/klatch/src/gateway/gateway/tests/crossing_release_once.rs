//! A due crossing is released once (#2504): the look, the post, the mark and the audit row are one write transaction,
//! so a second releaser (the daemon, `klatch review`, `klatch judge run`) cannot take the same item, and one that
//! stops half way leaves nothing behind. Every test uses a store on disk with its own connection per releaser.

use super::*;
use crate::domain::Verdict;
use crate::gateway::Notifier;
use crate::store::{ReviewResolution, SqliteStore, insecure_test_key, test_dir};
use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(30);

fn judge() -> Principal {
    Principal::unattributed("judge")
}

fn rev() -> Principal {
    Principal::unattributed("rev")
}

fn open_on(path: PathBuf) -> Gateway<SpyStore> {
    let store = SqliteStore::open_with_timeout(&path, &insecure_test_key(), WAIT).unwrap();
    Gateway::new(SpyStore::over(store), FixedClock(1_000), AllowAll)
}

/// alice has one crossing of a private message waiting for `open`, which she and bob have joined; rev reviews.
fn waiting(name: &str) -> (Gateway<SpyStore>, test_dir::TempDb, i64) {
    let path = test_dir::temp_db(name);
    let g = open_on(path.to_path_buf());
    g.store
        .policy_set("label:vault", Some("private"), 100)
        .unwrap();
    g.admin_set_clearance(&admin(), "alice", "private").unwrap();
    g.admin_set_clearance(&admin(), "rev", "private").unwrap();
    g.join(&alice(), "vault").unwrap();
    g.post(&alice(), "vault", "the plan is blue").unwrap();
    g.join(&alice(), "open").unwrap();
    g.join(&bob(), "open").unwrap();
    g.admin_set_reviewer(&admin(), "rev", true).unwrap();
    let id = g.request_crossing(&alice(), "vault", 1, "open").unwrap();
    (g, path, id)
}

/// An allow verdict recorded and not yet applied: what a releaser finds.
fn allowed(g: &Gateway<SpyStore>, id: i64) {
    let allow = ReviewResolution::new(id, "allow", "");
    assert!(g.store.resolve_review(&allow, 1_000).unwrap());
}

fn in_open(g: &Gateway<SpyStore>) -> usize {
    g.store.tail("open", 0, 10).unwrap().len()
}

fn crossing_audits(g: &Gateway<SpyStore>) -> Vec<String> {
    let log = g.admin_audit(&admin(), 50).unwrap();
    log.into_iter()
        .filter(|l| l.action == "crossing")
        .map(|l| l.detail)
        .collect()
}

enum Other {
    Ready,
    AtTheLock,
    Done,
}

/// Run `first` and, when it is about to post, a second releaser on its own connection. The first goes on only once the
/// second has either finished or asked for the write lock. Returns what the second released.
fn race(
    g: &Gateway<SpyStore>,
    path: PathBuf,
    first: impl FnOnce(&Gateway<SpyStore>),
) -> Vec<(i64, &'static str)> {
    let (tell, heard) = mpsc::channel();
    let (go, start) = mpsc::channel::<()>();
    // opened before the first releaser takes any lock: opening a store may itself write
    let other = std::thread::spawn(move || {
        let g = open_on(path);
        let at_lock = tell.clone();
        *g.store.before_atomically.borrow_mut() = Some(Box::new(move || {
            let _ = at_lock.send(Other::AtTheLock);
        }));
        tell.send(Other::Ready).unwrap();
        start.recv_timeout(WAIT).unwrap();
        let out = g.release_crossings(&judge());
        let _ = tell.send(Other::Done);
        out
    });
    assert!(matches!(heard.recv_timeout(WAIT), Ok(Other::Ready)));
    *g.store.before_post.borrow_mut() = Some(Box::new(move || {
        go.send(()).unwrap();
        heard.recv_timeout(WAIT).unwrap();
    }));
    first(g);
    assert!(
        g.store.before_post.borrow().is_none(),
        "the first releaser posted"
    );
    other.join().unwrap().unwrap()
}

#[test]
fn two_judge_passes_at_once_post_and_audit_a_crossing_once() {
    let (g, path, id) = waiting("release-two-judges");
    allowed(&g, id);
    let mut mine = Vec::new();
    let theirs = race(&g, path.to_path_buf(), |g| {
        mine = g.release_crossings(&judge()).unwrap();
    });
    assert_eq!(in_open(&g), 1, "posted {} times", in_open(&g));
    assert_eq!(crossing_audits(&g).len(), 1, "{:?}", crossing_audits(&g));
    assert_eq!((mine, theirs), (vec![(id, "released")], vec![]));
}

#[test]
fn a_judge_pass_during_a_reviewers_release_does_not_post_it_again() {
    let (g, path, id) = waiting("release-reviewer-judge");
    let theirs = race(&g, path.to_path_buf(), |g| {
        g.review_verdict(&rev(), id, &Verdict::Allow).unwrap();
    });
    assert_eq!(in_open(&g), 1, "posted {} times", in_open(&g));
    assert_eq!(crossing_audits(&g).len(), 1, "{:?}", crossing_audits(&g));
    assert!(theirs.is_empty(), "{theirs:?}");
}

/// A release that stops after the post and before its record is complete keeps none of it: the next run does the whole
/// thing, once.
fn stopped_half_way_then_run_again(name: &str, fail: fn(&SpyStore, bool)) {
    let (g, _path, id) = waiting(name);
    allowed(&g, id);
    fail(&g.store, true);
    assert!(g.release_crossings(&judge()).is_err());
    assert_eq!(in_open(&g), 0, "a post was kept without its record");
    assert_eq!(g.store.reviews(10).unwrap()[0].applied, "");
    assert!(crossing_audits(&g).is_empty());

    fail(&g.store, false);
    let out = g.release_crossings(&judge()).unwrap();
    assert_eq!(out, vec![(id, "released")]);
    assert_eq!(in_open(&g), 1, "posted {} times", in_open(&g));
    assert_eq!(crossing_audits(&g).len(), 1, "{:?}", crossing_audits(&g));
    assert!(g.release_crossings(&judge()).unwrap().is_empty());
}

#[test]
fn a_release_that_cannot_mark_the_item_posts_nothing() {
    stopped_half_way_then_run_again("release-no-mark", |s, on| s.fail_mark_applied.set(on));
}

#[test]
fn a_release_that_cannot_write_its_audit_row_posts_nothing() {
    stopped_half_way_then_run_again("release-no-audit", |s, on| s.fail_crossing_audit.set(on));
}

/// How many messages another connection sees in `open` each time the notifier is told of one.
struct SeenWhenTold {
    path: PathBuf,
    seen: Rc<RefCell<Vec<usize>>>,
}

impl Notifier for SeenWhenTold {
    fn posted(&self, _room: &str, _seq: i64, _sender: &str) {
        let other = open_on(self.path.clone());
        self.seen.borrow_mut().push(in_open(&other));
    }
}

#[test]
fn the_notifier_is_told_only_of_a_released_message_others_can_read() {
    let (g, path, id) = waiting("release-notify");
    allowed(&g, id);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let g = g.with_notifier(SeenWhenTold {
        path: path.to_path_buf(),
        seen: seen.clone(),
    });
    g.store.fail_mark_applied.set(true);
    assert!(g.release_crossings(&judge()).is_err());
    assert!(seen.borrow().is_empty(), "told of a post that was not kept");
    g.store.fail_mark_applied.set(false);
    g.release_crossings(&judge()).unwrap();
    assert_eq!(*seen.borrow(), vec![1]);
}

/// One run of the release applies at most `DRAIN_LIMIT` items; the next run takes the rest (#2293).
#[test]
fn one_run_releases_at_most_drain_limit_items() {
    let (g, _path, _id) = waiting("release-drain-limit");
    let over = crate::gateway::DRAIN_LIMIT as i64 + 1;
    // with the crossing `waiting` asked for, `over` items are due
    for seq in 2..=over {
        let item = crate::store::NewReview {
            room: "vault",
            seq,
            to_label: "public",
            reason: "",
            to_room: "open",
            requester: "alice",
        };
        g.store.enqueue_review(&item, 1_000).unwrap();
    }
    for row in g.store.pending_reviews(over as usize + 1).unwrap() {
        allowed(&g, row.id);
    }
    let first = g.release_crossings(&judge()).unwrap();
    assert_eq!(first.len(), crate::gateway::DRAIN_LIMIT);
    assert_eq!(g.release_crossings(&judge()).unwrap().len(), 1);
}

struct NoRelease;

impl crate::gateway::Guard for NoRelease {
    fn check(&self, _: &Principal, op: &crate::gateway::Operation) -> crate::domain::Result<()> {
        match op {
            crate::gateway::Operation::Admin { action, .. } if action == "release-crossings" => {
                Err(crate::domain::Error::Refused {
                    rule: "no-release".into(),
                    reason: "not now".into(),
                })
            }
            _ => Ok(()),
        }
    }
}

/// A release the guard refuses is kept in the refusal record (#2293).
#[test]
fn a_release_the_guard_refuses_is_recorded() {
    let (g, path, _id) = waiting("release-refused");
    let store = SqliteStore::open_with_timeout(&path, &insecure_test_key(), WAIT).unwrap();
    let refusing = Gateway::new(SpyStore::over(store), FixedClock(1_000), NoRelease);
    assert!(refusing.release_crossings(&judge()).is_err());
    let refusals = g.admin_refusals(&admin(), 50).unwrap();
    assert!(
        refusals.iter().any(|r| r.rule == "no-release"),
        "{refusals:?}"
    );
}

/// One run looks past at most `DRAIN_LIMIT` waiting items: a due item behind that many is left for a later run (#2293).
#[test]
fn one_run_looks_past_at_most_drain_limit_waiting_items() {
    let (g, _path, _id) = waiting("release-waiting-limit");
    let limit = crate::gateway::DRAIN_LIMIT as i64;
    let queue = |seq: i64, requester: &str| {
        let item = crate::store::NewReview {
            room: "vault",
            seq,
            to_label: "public",
            reason: "",
            to_room: "open",
            requester,
        };
        g.store.enqueue_review(&item, 1_000).unwrap()
    };
    // with the crossing `waiting` asked for, `limit` items of alice's, then one of bob's
    for n in 2..=limit {
        let body = format!("part {n} of the plan");
        let seq = g.post(&alice(), "vault", &body).unwrap().seq;
        queue(seq, "alice");
    }
    g.admin_set_clearance(&admin(), "bob", "private").unwrap();
    g.join(&bob(), "vault").unwrap();
    queue(1, "bob");
    for row in g.store.pending_reviews(limit as usize + 2).unwrap() {
        allowed(&g, row.id);
    }
    // alice has used up her limit, so each of hers waits
    g.admin_set_rate_limit(&admin(), Some((1, 3_600))).unwrap();
    assert!(g.release_crossings(&judge()).unwrap().is_empty());
}

/// A canary that belongs to another room and is not in the source room's name does not keep that name out of the
/// released message (#2293).
#[test]
fn an_unrelated_canary_does_not_keep_the_room_name_from_crossing() {
    let (g, _path, id) = waiting("release-name-canary");
    g.admin_set_room_label(&admin(), "marked", "private")
        .unwrap();
    allowed(&g, id);
    assert_eq!(
        g.release_crossings(&judge()).unwrap(),
        vec![(id, "released")]
    );
    let posted = g.store.tail("open", 0, 10).unwrap().remove(0);
    let shown = format!("{posted:?}");
    assert!(shown.contains("vault#1"), "{shown}");
}

//! #2383: a digest report with nothing to tell takes no writer lock. Another connection holds the lock, so any write
//! fails with `Busy` after 100 ms.

use super::*;
use crate::domain::Error;
use crate::store::test_dir::{TempDb, temp_db};
use crate::store::{NewReview, Seat, insecure_test_key};

/// A file store and a second connection that can hold the writer lock.
fn locked(name: &str) -> (SqliteStore, rusqlite::Connection, TempDb) {
    let path = temp_db(name);
    let s = SqliteStore::open_with_timeout(&path, &insecure_test_key(), Duration::from_millis(100))
        .unwrap();
    let holder = keyed(&path);
    (s, holder, path)
}

/// `report` run while the other connection holds the writer lock.
fn under_lock<T>(holder: &rusqlite::Connection, report: impl FnOnce() -> T) -> T {
    holder.execute_batch("BEGIN IMMEDIATE").unwrap();
    let out = report();
    holder.execute_batch("COMMIT").unwrap();
    out
}

fn ask(s: &SqliteStore, who: &str, now: i64) -> i64 {
    s.post(Seat::new("r", who), "seeking: x", now).unwrap().seq
}

fn say(s: &SqliteStore, who: &str, body: &str, now: i64) {
    s.post(Seat::new("r", who), body, now).unwrap();
}

/// With nothing to tell the report needs no lock; with news it does, tells nothing it could not record, and tells it
/// once afterwards.
fn takes_the_lock_only_with_news<T: std::fmt::Debug>(
    holder: &rusqlite::Connection,
    report: impl Fn(i64) -> crate::domain::Result<Vec<T>>,
    (quiet_at, news_at): (i64, i64),
) {
    let quiet = under_lock(holder, || report(quiet_at));
    assert!(
        quiet
            .expect("nothing to tell needs no writer lock")
            .is_empty()
    );
    let busy = under_lock(holder, || report(news_at));
    assert!(matches!(busy, Err(Error::Busy(_))), "{busy:?}");
    assert_eq!(report(news_at).unwrap().len(), 1, "told");
    let again = under_lock(holder, || report(news_at + 1));
    assert!(again.expect("already told needs no writer lock").is_empty());
}

#[test]
fn stale_asks_take_the_writer_lock_only_with_news() {
    let (s, holder, _path) = locked("stale-lock");
    ask(&s, "alice", 10);
    takes_the_lock_only_with_news(
        &holder,
        |now| s.stale_asks(Seat::new("r", "alice"), now, 100),
        (50, 200),
    );
}

#[test]
fn escalated_asks_take_the_writer_lock_only_with_news() {
    let (s, holder, _path) = locked("escalated-lock");
    let a = ask(&s, "alice", 10);
    say(&s, "h1", &format!("declined #{a} cannot: no"), 11);
    let report = |now| s.escalated_asks("r", "alice", now);
    assert!(
        under_lock(&holder, || report(12))
            .expect("one decline is no news")
            .is_empty()
    );
    say(&s, "h2", &format!("declined #{a} cannot: no"), 13);
    let busy = under_lock(&holder, || report(14));
    assert!(matches!(busy, Err(Error::Busy(_))), "{busy:?}");
    assert_eq!(report(14).unwrap().len(), 1);
    assert!(
        under_lock(&holder, || report(15))
            .expect("already told")
            .is_empty()
    );
}

#[test]
fn lapsed_asks_take_the_writer_lock_only_with_news() {
    let (s, holder, _path) = locked("lapsed-lock");
    let a = ask(&s, "alice", 10);
    s.claim(
        &ClaimRequest::new(("r", "bob"), &format!("ask:{a}"), 90, "").scoped("*"),
        10,
    )
    .unwrap();
    takes_the_lock_only_with_news(&holder, |now| s.lapsed_asks("r", "alice", now), (50, 200));
}

#[test]
fn claim_ages_take_the_writer_lock_only_with_news() {
    let (s, holder, _path) = locked("ages-lock");
    s.claim(&ClaimRequest::new(("r", "alice"), "a", 86_400, ""), 1_000)
        .unwrap();
    takes_the_lock_only_with_news(
        &holder,
        |now| s.claim_ages("r", "alice", now),
        (2_000, 8_200),
    );
}

#[test]
fn deadlock_notices_take_the_writer_lock_only_with_a_marked_wait() {
    let (s, holder, _path) = locked("cycle-lock");
    let take =
        |who: &str, path: &str, now| s.claim(&ClaimRequest::new(("r", who), path, 1_000, ""), now);
    take("carol", "p", 0).unwrap();
    take("alice", "q", 0).unwrap();
    assert!(take("alice", "p", 1).is_err());
    assert!(take("bob", "q", 2).is_err());
    let quiet = under_lock(&holder, || s.deadlock_notices("r", "alice", 2));
    assert!(quiet.expect("no cycle yet").is_empty());
    s.release("r", "carol", "p").unwrap();
    take("bob", "p", 3).unwrap();
    let busy = under_lock(&holder, || s.deadlock_notices("r", "alice", 4));
    assert!(matches!(busy, Err(Error::Busy(_))), "{busy:?}");
    assert_eq!(s.deadlock_notices("r", "alice", 4).unwrap().len(), 1);
    let again = under_lock(&holder, || s.deadlock_notices("r", "alice", 5));
    assert!(again.expect("told").is_empty());
}

#[test]
fn crossing_notices_take_the_writer_lock_only_with_news() {
    let (s, holder, _path) = locked("crossing-lock");
    let quiet = under_lock(&holder, || s.crossing_notices("v", "alice"));
    assert!(quiet.expect("no crossing").is_empty());
    s.enqueue_review(
        &NewReview::new("v", 1, "public", "crossing").crossing("open", "alice"),
        1,
    )
    .unwrap();
    let busy = under_lock(&holder, || s.crossing_notices("v", "alice"));
    assert!(matches!(busy, Err(Error::Busy(_))), "{busy:?}");
    assert_eq!(s.crossing_notices("v", "alice").unwrap().len(), 1);
    let again = under_lock(&holder, || s.crossing_notices("v", "alice"));
    assert!(again.expect("told that it waits").is_empty());
}

/// The three ask reports of a digest read the room's asks once between them. Alice has no ask of her own here, so the
/// checks of what is due read nothing more, and the whole call costs what one `open_asks` costs.
#[test]
fn idle_ask_reports_read_the_rooms_asks_once() {
    let s = store();
    ask(&s, "bob", 10);
    let reads = |f: &dyn Fn()| {
        let before = s.selects.get();
        f();
        s.selects.get() - before
    };
    let one_look = reads(&|| {
        s.open_asks("r", 500).unwrap();
    });
    let all_three = reads(&|| {
        s.ask_reports(Seat::new("r", "alice"), 500, 100).unwrap();
    });
    assert_eq!(all_three, one_look);
}

/// Inside a caller's transaction there is no snapshot to open: the report joins it, as it did before.
#[test]
fn a_report_inside_a_callers_transaction_joins_it() {
    let s = store();
    ask(&s, "alice", 10);
    let mut told = 0;
    s.atomically(&mut || {
        told = s.stale_asks(Seat::new("r", "alice"), 200, 100)?.len();
        s.claim_ages("r", "alice", 200).map(|_| ())
    })
    .unwrap();
    assert_eq!(told, 1);
}

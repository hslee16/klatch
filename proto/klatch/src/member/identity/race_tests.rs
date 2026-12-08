//! Two processes naming their session at once (#2348). The interleaving is forced, not raced: the first caller's store
//! runs the second caller, on its own handle of the same file, at the point between the first one's lookups and its
//! insert. No thread and no clock decide the order.

use super::*;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

type Handle = crate::store::test_dir::In<SqliteStore>;
type Other = Arc<Mutex<SqliteStore>>;
type Outcome = Arc<Mutex<Option<Result<String>>>>;
/// A session id and the name its harness gives it.
type Session = (&'static str, &'static str);

/// A store, and a second handle on its file that gives up on the write lock at once: it stands for another process,
/// and a refusal is how this single thread sees that the process would have had to wait.
fn two_processes(tag: &str) -> (Handle, Other) {
    let mut second = None;
    let first = crate::store::test_dir::In::new(&format!("session-race-{tag}"), |dir| {
        let key = crate::store::insecure_test_key();
        let path: &Path = &dir.join("klatch.db");
        let first = SqliteStore::open(path, &key).unwrap();
        let busy = Duration::from_millis(20);
        second = Some(SqliteStore::open_with_timeout(path, &key, busy).unwrap());
        first
    });
    (first, Arc::new(Mutex::new(second.unwrap())))
}

/// Run `other` naming session `sid` as `name` just as the first store is about to insert its own choice.
fn interleave(first: &SqliteStore, other: &Other, (sid, name): Session) -> Outcome {
    let outcome: Outcome = Arc::default();
    let (other, out) = (other.clone(), outcome.clone());
    *first.before_note_session.borrow_mut() = Some(Box::new(move || {
        *out.lock().unwrap() = Some(name_it(&other, (sid, name), 2));
    }));
    outcome
}

fn name_it(store: &Other, (sid, name): Session, now: i64) -> Result<String> {
    ensure_session_member(&*store.lock().unwrap(), sid, Some(name), now)
}

/// What the second process ends up with: what it got in the window, else, having had to wait, what it gets once the
/// first is done.
fn settled(outcome: &Outcome, other: &Other, session: Session) -> String {
    let in_the_window = outcome.lock().unwrap().take();
    in_the_window
        .expect("the window was reached")
        .unwrap_or_else(|_| name_it(other, session, 3).unwrap())
}

#[test]
fn two_sessions_that_start_together_with_one_name_become_two_members() {
    let (first, other) = two_processes("two");
    let second = ("sid-bbbb2222", "proj");
    let outcome = interleave(&first, &other, second);
    let a = ensure_session_member(&*first, "sid-aaaa1111", Some("proj"), 1).unwrap();
    let b = settled(&outcome, &other, second);
    assert_ne!(a, b, "two sessions share one member name");
    assert_eq!((a.as_str(), b.as_str()), ("proj", "proj-sidb"));
    for (sid, member) in [("sid-aaaa1111", &a), ("sid-bbbb2222", &b)] {
        assert_eq!(
            first.member_of_session(sid).unwrap().as_ref(),
            Some(member),
            "the name returned is the name kept"
        );
    }
}

#[test]
fn two_hooks_of_one_session_that_start_together_agree_on_one_member() {
    let (first, other) = two_processes("same");
    // the second hook saw a renamed registry record, so its own choice would differ
    let second = ("sid-aaaa1111", "renamed");
    let outcome = interleave(&first, &other, second);
    let a = ensure_session_member(&*first, "sid-aaaa1111", Some("proj"), 1).unwrap();
    let b = settled(&outcome, &other, second);
    assert_eq!(a, b, "one session was given two names");
    assert_eq!(
        first.member_of_session("sid-aaaa1111").unwrap(),
        Some(a),
        "the name returned is the name kept"
    );
}

/// A process that found no name, then had to wait for the lock, finds the one noted while it waited.
#[test]
fn the_naming_step_keeps_a_name_noted_while_it_waited_for_the_lock() {
    let (first, _other) = two_processes("waited");
    first.note_session("sid-aaaa1111", "proj", 1).unwrap();
    let got = name_session(&*first, "sid-aaaa1111", "renamed", 2).unwrap();
    assert_eq!(got, "proj");
    assert_eq!(
        first.member_of_session("sid-aaaa1111").unwrap().as_deref(),
        Some("proj")
    );
}

/// The lock is for naming only: a session that has its name reads it while another process is writing.
#[test]
fn a_session_that_has_its_name_does_not_wait_for_the_write_lock() {
    let (first, other) = two_processes("known");
    ensure_session_member(&*first, "sid-aaaa1111", Some("proj"), 1).unwrap();
    first
        .atomically(&mut || {
            let got = name_it(&other, ("sid-aaaa1111", "proj"), 2);
            assert_eq!(got.ok().as_deref(), Some("proj"));
            Ok(())
        })
        .unwrap();
}

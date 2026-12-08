//! Two members whose first acts on one new room overlap (#2508). The interleaving is forced, not raced: the second
//! member, on its own handle of the same file, runs inside a window the first one passes through (the guard's answer
//! to "may you create it", and the write of the grantor). No thread and no clock decide the order.

use super::*;
use crate::gateway::test_support::SpyStore;
use crate::gateway::{AllowAll, FixedClock, Guard};
use crate::store::areas::*;
use crate::store::test_dir::{TempDb, temp_db};
use crate::store::{SqliteStore, insecure_test_key};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

type First = Gateway<SpyStore>;
/// What runs once, when the first member has been asked whether it may create the room.
type Window = Rc<RefCell<Option<Box<dyn FnOnce()>>>>;
type Act = fn(&First, &Principal) -> Result<()>;

/// Every call that can make a room's first row.
const FIRST_ACTS: &[(&str, Act)] = &[
    ("post", |g, who| g.post(who, "fresh", "from a").map(drop)),
    ("join", |g, who| g.join(who, "fresh")),
    ("status", |g, who| g.set_status(who, "fresh", "here")),
    ("mute", |g, who| g.set_muted(who, "fresh", true)),
];

struct OnCreation(Window);

impl Guard for OnCreation {
    fn check(&self, _who: &Principal, op: &Operation) -> Result<()> {
        if matches!(op, Operation::CreateRoom { .. }) {
            let run = self.0.borrow_mut().take();
            if let Some(run) = run {
                run();
            }
        }
        Ok(())
    }
}

fn alice() -> Principal {
    Principal::unattributed("alice")
}

fn bob() -> Principal {
    Principal::unattributed("bob")
}

fn admin() -> Principal {
    Principal::unattributed("admin")
}

fn handle(db: &TempDb, wait_ms: u64) -> SqliteStore {
    let wait = Duration::from_millis(wait_ms);
    SqliteStore::open_with_timeout(db, &insecure_test_key(), wait).unwrap()
}

/// alice's gateway, with the window it will pass through, and a second gateway on the same file for the other member.
fn two_members(db: &TempDb) -> (First, Window, Rc<First>) {
    let window = Window::default();
    let guard = OnCreation(window.clone());
    let a = Gateway::new(SpyStore::over(handle(db, 5000)), FixedClock(100), guard);
    let b = SpyStore::over(handle(db, 100));
    let b = Gateway::new(b, FixedClock(100), AllowAll);
    (a, window, Rc::new(b))
}

fn creations(g: &First) -> Vec<String> {
    g.admin_audit(&admin(), 50)
        .unwrap()
        .into_iter()
        .filter(|a| a.action == "create-room")
        .map(|a| a.detail)
        .collect()
}

#[test]
fn the_member_that_made_the_room_first_stays_its_creator() {
    for (name, act) in FIRST_ACTS {
        let db = temp_db("create-race");
        let (a, window, b) = two_members(&db);
        let rival = b.clone();
        // bob makes the room, and grants in it, while alice is between her check and her first write
        *window.borrow_mut() = Some(Box::new(move || {
            rival.post(&bob(), "fresh", "from b").unwrap();
            rival
                .grant_room_clearance(&bob(), "fresh", "carol", "public")
                .unwrap();
        }));
        act(&a, &alice()).unwrap_or_else(|e| panic!("{name}: {e}"));

        assert_eq!(
            b.room_grantor("fresh").unwrap().as_deref(),
            Some("bob"),
            "{name}: the later member took the grantor"
        );
        assert_eq!(creations(&a), ["created by bob"], "{name}");
        assert!(
            a.store
                .policy_get("room-clear:fresh:carol")
                .unwrap()
                .is_some(),
            "{name}: the grant made in between was cleared"
        );
        // alice's own act still took effect
        assert!(
            b.who(&bob(), "fresh")
                .unwrap()
                .iter()
                .any(|m| m.name == "alice"),
            "{name}: the later member's act was lost"
        );
    }
}

/// Until the grantor is written nobody else sees the room: the first row and the record of its creation are one step.
#[test]
fn the_first_write_and_the_record_of_the_creation_are_one_transaction() {
    for (name, act) in FIRST_ACTS {
        let db = temp_db("create-atomic");
        let (a, _window, _b) = two_members(&db);
        let onlooker = handle(&db, 100);
        let seen = Rc::new(RefCell::new(None));
        let out = seen.clone();
        *a.store.before_policy_set.borrow_mut() = Some(Box::new(move |key| {
            if key == "grantor:fresh" {
                let rows = (
                    onlooker.head("fresh").unwrap(),
                    onlooker.members("fresh").unwrap().len(),
                );
                *out.borrow_mut() = Some(rows);
            }
        }));
        act(&a, &alice()).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(
            *seen.borrow(),
            Some((0, 0)),
            "{name}: the room was visible before it had a grantor"
        );
        assert_eq!(
            a.room_grantor("fresh").unwrap().as_deref(),
            Some("alice"),
            "{name}"
        );
        assert_eq!(creations(&a), ["created by alice"], "{name}");
    }
}

/// A record that cannot be written leaves no room behind, so the next call is a creation again.
#[test]
fn a_creation_whose_record_fails_leaves_no_room() {
    for (name, act) in FIRST_ACTS {
        let db = temp_db("create-rollback");
        let (a, _window, b) = two_members(&db);
        *a.store.before_policy_set.borrow_mut() = Some(Box::new(|key| {
            assert_ne!(key, "grantor:fresh", "the record fails");
        }));
        let run = std::panic::AssertUnwindSafe(|| act(&a, &alice()));
        assert!(std::panic::catch_unwind(run).is_err(), "{name}");
        assert!(b.who(&bob(), "fresh").unwrap().is_empty(), "{name}");
        b.join(&bob(), "fresh").unwrap();
        assert_eq!(
            b.room_grantor("fresh").unwrap().as_deref(),
            Some("bob"),
            "{name}"
        );
    }
}

/// An act in a room that exists asks the guard nothing about creating it and records nothing.
#[test]
fn a_room_that_exists_is_not_created_again() {
    for (name, act) in FIRST_ACTS {
        let db = temp_db("create-existing");
        let (a, window, b) = two_members(&db);
        b.join(&bob(), "fresh").unwrap();
        *window.borrow_mut() = Some(Box::new(|| panic!("asked to create a room that exists")));
        act(&a, &alice()).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(creations(&a), ["created by bob"], "{name}");
        assert_eq!(
            a.room_grantor("fresh").unwrap().as_deref(),
            Some("bob"),
            "{name}"
        );
    }
}

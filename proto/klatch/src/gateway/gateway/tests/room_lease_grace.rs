//! #3187: the owner of a room (its creator, the room grantor) may set a shorter lease grace for that room, so a gone
//! holder's claims there lapse sooner for agent rooms. Never below 30 s, never longer than the grace in force, never
//! by anyone but the owner, and a claim cannot set its own. Other rooms keep the grace they had.

use super::*;
use crate::gateway::gateway::lease::{LeaseSource, Observed};
use crate::harness::Verdict;
use std::cell::RefCell;

#[derive(Clone, Default)]
struct Fake(Rc<RefCell<Option<Observed>>>);

impl LeaseSource for Fake {
    fn observe(&self, _member: &str, _session: &str, _now_ms: u64) -> Option<Observed> {
        *self.0.borrow()
    }
}

fn gone() -> Option<Observed> {
    Some(Observed {
        verdict: Verdict::Gone,
        quiet_for_ms: None,
    })
}

/// alice created `r` and `s` (so she owns both), holds a long claim `p` in each at t = 1000 and has a session; bob asks.
fn setup() -> (Gateway<SpyStore>, Rc<std::cell::Cell<i64>>, Fake) {
    let (g, t) = timed();
    let fake = Fake::default();
    let g = g.with_leases(fake.clone());
    g.store_for_tests()
        .note_session("sess-a", "alice", 0)
        .unwrap();
    for room in ["r", "s"] {
        g.join(&alice(), room).unwrap();
        g.claim(&alice(), room, &ClaimSpec::new("p", 20_000, ""))
            .unwrap();
    }
    (g, t, fake)
}

fn bob_can_take(g: &Gateway<SpyStore>, room: &str) -> bool {
    g.claim(&bob(), room, &ClaimSpec::new("p", 100, "")).is_ok()
}

#[test]
fn the_room_owner_sets_a_shorter_grace_and_a_gone_holders_claim_lapses_by_it() {
    let (g, t, fake) = setup();
    g.set_room_lease_grace(&alice(), "r", Some(60)).unwrap();
    *fake.0.borrow_mut() = gone();
    t.set(1_010);
    g.claims(&bob(), "r").unwrap();
    t.set(1_010 + 50);
    assert!(!bob_can_take(&g, "r"), "inside the room's grace it lingers");
    t.set(1_010 + 61);
    assert!(bob_can_take(&g, "r"), "the room's 60 s grace is over");
}

#[test]
fn another_room_keeps_the_default_grace() {
    let (g, t, fake) = setup();
    g.set_room_lease_grace(&alice(), "r", Some(60)).unwrap();
    *fake.0.borrow_mut() = gone();
    t.set(1_010);
    g.claims(&bob(), "r").unwrap();
    t.set(1_010 + 100);
    assert!(!bob_can_take(&g, "s"), "room s was not changed");
    t.set(1_010 + 301);
    assert!(bob_can_take(&g, "s"));
}

#[test]
fn only_the_room_owner_may_set_it() {
    let (g, _t, _fake) = setup();
    g.join(&bob(), "r").unwrap();
    let e = g.set_room_lease_grace(&bob(), "r", Some(60)).unwrap_err();
    assert!(
        matches!(&e, Error::Refused { rule, .. } if rule == "room-owner"),
        "{e:?}"
    );
    assert_eq!(g.room_lease_grace("r").unwrap(), None, "nothing was stored");
}

#[test]
fn it_is_never_below_30_seconds_or_longer_than_the_grace_in_force() {
    let (g, _t, _fake) = setup();
    for bad in [0, 1, 29, -5, 301, 100_000] {
        let e = g
            .set_room_lease_grace(&alice(), "r", Some(bad))
            .unwrap_err();
        assert!(matches!(e, Error::Invalid(_)), "{bad}: {e:?}");
    }
    assert_eq!(g.room_lease_grace("r").unwrap(), None);
    g.set_room_lease_grace(&alice(), "r", Some(30)).unwrap();
    assert_eq!(g.room_lease_grace("r").unwrap(), Some(30));
    g.set_room_lease_grace(&alice(), "r", Some(300)).unwrap();
    assert_eq!(g.room_lease_grace("r").unwrap(), Some(300));
}

#[test]
fn off_puts_the_default_back() {
    let (g, t, fake) = setup();
    g.set_room_lease_grace(&alice(), "r", Some(60)).unwrap();
    g.set_room_lease_grace(&alice(), "r", None).unwrap();
    assert_eq!(g.room_lease_grace("r").unwrap(), None);
    *fake.0.borrow_mut() = gone();
    t.set(1_010);
    g.claims(&bob(), "r").unwrap();
    t.set(1_010 + 100);
    assert!(!bob_can_take(&g, "r"), "the default 300 s applies again");
}

#[test]
fn a_room_grace_longer_than_a_later_lower_global_grace_never_lengthens_it() {
    let (g, t, fake) = setup();
    g.set_room_lease_grace(&alice(), "r", Some(200)).unwrap();
    g.admin_set_lease_grace(&admin(), Some(100)).unwrap();
    *fake.0.borrow_mut() = gone();
    t.set(1_010);
    g.claims(&bob(), "r").unwrap();
    t.set(1_010 + 101);
    assert!(bob_can_take(&g, "r"), "the shorter of the two rules");
}

#[test]
fn an_unprobed_or_live_holder_is_not_touched() {
    let (g, t, fake) = setup();
    g.set_room_lease_grace(&alice(), "r", Some(30)).unwrap();
    *fake.0.borrow_mut() = Some(Observed {
        verdict: Verdict::Working,
        quiet_for_ms: Some(1000),
    });
    t.set(1_010 + 100);
    g.claims(&bob(), "r").unwrap();
    assert!(!bob_can_take(&g, "r"), "a live holder keeps its claim");
}

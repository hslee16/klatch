//! Has the process behind another member's session exited? (#790, DESIGN item 96.) Only the probe's `Gone` says yes;
//! everything it cannot read, and every member it cannot probe, says no: unknown counts as alive.

use super::*;
use crate::gateway::gateway::lease::{LeaseSource, Observed};
use crate::harness::Verdict;
use std::cell::RefCell;

/// A made-up probe whose answer the test sets.
#[derive(Clone, Default)]
struct Fake(Rc<RefCell<Option<Observed>>>);

impl LeaseSource for Fake {
    fn observe(&self, _member: &str, _session: &str, _now_ms: u64) -> Option<Observed> {
        *self.0.borrow()
    }
}

fn says(verdict: Verdict) -> Option<Observed> {
    Some(Observed {
        verdict,
        quiet_for_ms: None,
    })
}

/// alice and bob share room `r`; alice has a session; the probe answers `fake`.
fn setup() -> (Gateway<SpyStore>, Fake) {
    let fake = Fake::default();
    let g = open().with_leases(fake.clone());
    g.join(&alice(), "r").unwrap();
    g.join(&bob(), "r").unwrap();
    g.store_for_tests()
        .note_session("sess-a", "alice", 0)
        .unwrap();
    (g, fake)
}

#[test]
fn a_gone_verdict_says_the_process_exited() {
    let (g, fake) = setup();
    *fake.0.borrow_mut() = says(Verdict::Gone);
    assert!(g.process_exited(&bob(), "r", "alice").unwrap());
}

#[test]
fn every_other_verdict_says_it_did_not() {
    let (g, fake) = setup();
    for verdict in [
        Verdict::Working,
        Verdict::WaitingOnTool,
        Verdict::WaitingOnHuman,
        Verdict::Stuck,
        Verdict::Unknown,
    ] {
        *fake.0.borrow_mut() = says(verdict);
        assert!(
            !g.process_exited(&bob(), "r", "alice").unwrap(),
            "{verdict:?}"
        );
    }
}

#[test]
fn a_record_the_probe_cannot_read_changes_nothing() {
    let (g, fake) = setup();
    *fake.0.borrow_mut() = None;
    assert!(!g.process_exited(&bob(), "r", "alice").unwrap());
}

#[test]
fn a_member_with_no_session_is_never_probed() {
    // bob has no session record (a bot): the fake would say Gone for anyone it was asked about
    let (g, fake) = setup();
    *fake.0.borrow_mut() = says(Verdict::Gone);
    assert!(!g.process_exited(&alice(), "r", "bob").unwrap());
}

#[test]
fn a_gateway_with_no_lease_source_says_no() {
    let g = open();
    g.join(&alice(), "r").unwrap();
    g.join(&bob(), "r").unwrap();
    g.store_for_tests()
        .note_session("sess-a", "alice", 0)
        .unwrap();
    assert!(!g.process_exited(&bob(), "r", "alice").unwrap());
}

#[test]
fn only_a_member_of_the_room_is_answered_about() {
    // the room's access rule is the one for `who` (the guard decides who may look); within it, a name that is
    // not in the room is not probed, so a process is never reported for someone outside it
    let (g, fake) = setup();
    *fake.0.borrow_mut() = says(Verdict::Gone);
    let carol = Principal::unattributed("carol");
    g.join(&carol, "other").unwrap();
    assert!(!g.process_exited(&carol, "other", "alice").unwrap());
}

#[test]
fn the_exited_members_of_a_room_are_those_with_a_session_the_probe_finds_gone() {
    let (g, fake) = setup();
    *fake.0.borrow_mut() = says(Verdict::Gone);
    // bob has no session record, so he is never probed
    assert_eq!(g.exited_members(&bob(), "r").unwrap(), ["alice"]);
    for seen in [says(Verdict::Working), says(Verdict::Unknown), None] {
        *fake.0.borrow_mut() = seen;
        assert!(g.exited_members(&bob(), "r").unwrap().is_empty());
    }
}

#[test]
fn a_gateway_with_no_lease_source_has_no_exited_members() {
    let g = open();
    g.join(&alice(), "r").unwrap();
    g.store_for_tests()
        .note_session("sess-a", "alice", 0)
        .unwrap();
    assert!(g.exited_members(&alice(), "r").unwrap().is_empty());
}

/// A probe that says gone and writes down who it was asked about and at what millisecond.
#[derive(Clone, Default)]
struct Asked(Rc<RefCell<Vec<(String, u64)>>>);

impl LeaseSource for Asked {
    fn observe(&self, member: &str, _session: &str, now_ms: u64) -> Option<Observed> {
        self.0.borrow_mut().push((member.to_string(), now_ms));
        says(Verdict::Gone)
    }
}

/// alice and bob in `r`, a session each for alice and for `ghost` (who is in no room); the clock is at second 100.
fn asked() -> (Gateway<SpyStore>, Asked) {
    let probe = Asked::default();
    let g = open().with_leases(probe.clone());
    g.join(&alice(), "r").unwrap();
    g.join(&bob(), "r").unwrap();
    for (session, member) in [("sess-a", "alice"), ("sess-g", "ghost")] {
        g.store_for_tests()
            .note_session(session, member, 0)
            .unwrap();
    }
    (g, probe)
}

#[test]
fn every_probe_is_given_the_clock_in_milliseconds() {
    let (g, probe) = asked();
    g.claim(&alice(), "r", &ClaimSpec::new("src/a", 500, ""))
        .unwrap();
    let claims = g.store.claims("r", 100).unwrap();
    let members = g.store.members("r").unwrap();
    let served = [crate::domain::Served {
        ask: 1,
        asker: "alice".into(),
        answered: false,
    }];
    probe.0.borrow_mut().clear();
    g.process_exited(&bob(), "r", "alice").unwrap();
    g.exited_members(&bob(), "r").unwrap();
    g.exited_askers(&served, &members, 100).unwrap();
    g.dead_holder_events("r", &claims).unwrap();
    let seen = probe.0.borrow();
    assert_eq!(*seen, vec![("alice".to_string(), 100_000); 4]);
}

#[test]
fn an_exited_asker_is_listed_once_and_only_while_a_member() {
    let (g, probe) = asked();
    let members = g.store.members("r").unwrap();
    let served: Vec<_> = ["alice", "alice", "ghost"]
        .iter()
        .zip(1..)
        .map(|(asker, ask)| crate::domain::Served {
            ask,
            asker: (*asker).into(),
            answered: false,
        })
        .collect();
    assert_eq!(
        g.exited_askers(&served, &members, 100).unwrap(),
        ["alice"],
        "ghost left the room, alice asked twice"
    );
    assert!(probe.0.borrow().iter().all(|(m, _)| m == "alice"));
}

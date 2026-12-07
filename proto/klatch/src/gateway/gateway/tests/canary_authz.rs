//! A canary pauses a room only for a caller whose act would otherwise have been allowed there (#2337). Every other
//! caller is refused and recorded all the same, and the room keeps the state it had.

use super::*;
use crate::domain::AskRef;

/// A private room `vault` with a planted canary that bob may read; returns the canary's token.
fn plant(g: &Gateway<SpyStore>) -> String {
    g.admin_set_clearance(&admin(), "bob", "private").unwrap();
    g.admin_set_room_label(&admin(), "vault", "private")
        .unwrap();
    let body = g.store.tail("vault", 0, 10).unwrap()[0].body.clone();
    body.rsplit(' ').next().unwrap().to_string()
}

fn planted() -> (Gateway<SpyStore>, String) {
    let g = open();
    let token = plant(&g);
    (g, token)
}

fn state(g: &Gateway<SpyStore>, room: &str) -> Option<String> {
    g.store.room_state(room).unwrap()
}

/// Every write that carries text, aimed by bob at `room` with the token: each is refused with `canary`.
fn every_write(g: &Gateway<SpyStore>, room: &str, token: &str) {
    let with_snippet = AskRef {
        kind: "log".into(),
        value: "ci.log".into(),
        label: None,
        snippet: Some(format!("saw {token}")),
    };
    let errors = [
        g.post(&bob(), room, token).unwrap_err(),
        g.set_status(&bob(), room, token).unwrap_err(),
        g.claim(&bob(), room, &ClaimSpec::new("p", 10, token))
            .unwrap_err(),
        g.release_with_note(&bob(), (room, "p"), token).unwrap_err(),
        g.post_ask(&bob(), (room, "seeking: x", None), None, &[with_snippet])
            .unwrap_err(),
    ];
    for e in errors {
        let msg = e.to_string();
        assert!(!msg.contains(token), "{msg}");
        assert!(!msg.contains("is paused"), "{msg}");
        assert!(msg.contains("next step: "), "{msg}");
        assert_eq!(rule_of(e), "canary");
    }
}

/// The act is still noticed: a refusal record and a `tripwire` audit row that says the room was not paused.
fn recorded_without_a_pause(g: &Gateway<SpyStore>, room: &str, token: &str) {
    let refusals = g.admin_refusals(&admin(), 50).unwrap();
    assert!(
        refusals
            .iter()
            .any(|r| r.rule == "canary" && r.member == "bob" && r.room == room),
        "{refusals:?}"
    );
    let acts = g.admin_audit(&admin(), 50).unwrap();
    let trip = acts
        .iter()
        .find(|a| a.action == "tripwire" && a.target == room)
        .expect("a tripwire act");
    assert!(
        trip.detail.contains("vault") && trip.detail.contains("bob"),
        "{trip:?}"
    );
    assert!(trip.detail.contains("not paused"), "{trip:?}");
    assert!(!format!("{acts:?}{refusals:?}").contains(token));
}

fn cannot_pause(g: &Gateway<SpyStore>, room: &str, token: &str) {
    let before = state(g, room);
    every_write(g, room, token);
    assert_eq!(state(g, room), before);
    recorded_without_a_pause(g, room, token);
}

#[test]
fn a_removed_member_cannot_pause_the_room() {
    let (g, token) = planted();
    g.post(&alice(), "town", "hello").unwrap();
    g.admin_remove_member(&admin(), "town", "bob").unwrap();
    cannot_pause(&g, "town", &token);
    g.post(&alice(), "town", "still open").unwrap();
}

#[test]
fn a_member_stopped_by_the_breaker_cannot_pause_another_room() {
    let (g, token) = planted();
    for room in ["a", "b", "c", "d", "e"] {
        g.post(&alice(), room, "hello").unwrap();
        assert_eq!(rule_of(g.post(&bob(), room, &token).unwrap_err()), "canary");
        // bob may write here, so the wire does its job until the breaker stops him
        assert_eq!(state(&g, room).as_deref(), Some("tripped"), "{room}");
    }
    g.post(&alice(), "town", "hello").unwrap();
    cannot_pause(&g, "town", &token);
}

#[test]
fn nothing_is_paused_while_the_admin_has_paused_everything() {
    let (g, token) = planted();
    g.post(&alice(), "town", "hello").unwrap();
    g.admin_pause(&admin(), true).unwrap();
    cannot_pause(&g, "town", &token);
    g.admin_pause(&admin(), false).unwrap();
    g.post(&alice(), "town", "still open").unwrap();
}

#[test]
fn a_member_without_clearance_cannot_pause_the_room() {
    let (g, token) = planted();
    g.admin_set_room_label(&admin(), "higher", "private")
        .unwrap();
    g.admin_set_clearance(&admin(), "bob", "public").unwrap();
    cannot_pause(&g, "higher", &token);
}

#[test]
fn a_third_member_cannot_pause_a_direct_message_of_two_others() {
    let (g, token) = planted();
    let carol = Principal::unattributed("carol");
    let (room, _) = g.dm(&alice(), "carol", "hello", None).unwrap();
    cannot_pause(&g, &room, &token);
    g.post(&carol, &room, "still open").unwrap();
    // a name reserved for direct messages that no pair has
    cannot_pause(&g, "dm.x.y", &token);
}

#[test]
fn a_closed_room_stays_closed_and_not_tripped() {
    let (g, token) = planted();
    g.post(&alice(), "town", "hello").unwrap();
    g.admin_close_room(&admin(), "town", true).unwrap();
    // a release is allowed in a closed room, but bob holds nothing there
    cannot_pause(&g, "town", &token);
    assert_eq!(state(&g, "town").as_deref(), Some("closed"));
}

#[test]
fn a_run_room_of_no_open_run_cannot_be_paused() {
    let (g, token) = planted();
    cannot_pause(&g, "run.nope.lobby", &token);
}

/// Refuses bob every post, claim, release and status in `town`, and every room creation.
struct DenyBob;
impl Guard for DenyBob {
    fn check(&self, who: &Principal, op: &Operation) -> Result<()> {
        let denied = who.member == "bob"
            && (matches!(op, Operation::CreateRoom { .. }) || op.room() == Some("town"));
        if !denied {
            return Ok(());
        }
        Err(Error::Refused {
            rule: "no-bob".into(),
            reason: "no".into(),
        })
    }
}

#[test]
fn a_member_the_guard_refuses_cannot_pause_the_room() {
    let g = Gateway::new(SpyStore::new(), FixedClock(100), DenyBob);
    let token = plant(&g);
    g.post(&alice(), "town", "hello").unwrap();
    cannot_pause(&g, "town", &token);
}

#[test]
fn a_member_who_may_not_make_a_room_cannot_pause_one_that_does_not_exist() {
    let g = Gateway::new(SpyStore::new(), FixedClock(100), DenyBob);
    let token = plant(&g);
    cannot_pause(&g, "nowhere", &token);
    g.post(&alice(), "nowhere", "alice makes it").unwrap();
}

#[test]
fn a_release_note_for_a_claim_the_caller_does_not_hold_pauses_nothing() {
    let (g, token) = planted();
    g.claim(&alice(), "town", &ClaimSpec::new("p", 100, ""))
        .unwrap();
    for room in ["town", "nowhere"] {
        assert_eq!(
            rule_of(
                g.release_with_note(&bob(), (room, "p"), &token)
                    .unwrap_err()
            ),
            "canary"
        );
        assert_eq!(state(&g, room), None, "{room}");
    }
}

#[test]
fn a_holder_still_cleared_pauses_the_room_with_a_release_note() {
    let (g, token) = planted();
    g.claim(&bob(), "town", &ClaimSpec::new("p", 100, ""))
        .unwrap();
    assert_eq!(
        rule_of(
            g.release_with_note(&bob(), ("town", "p"), &token)
                .unwrap_err()
        ),
        "canary"
    );
    assert_eq!(state(&g, "town").as_deref(), Some("tripped"));
}

#[test]
fn a_holder_who_lost_clearance_pauses_nothing_with_a_release_note() {
    let (g, token) = planted();
    g.claim(&bob(), "town", &ClaimSpec::new("p", 100, ""))
        .unwrap();
    g.admin_set_room_label(&admin(), "town", "private").unwrap();
    g.admin_set_clearance(&admin(), "bob", "public").unwrap();
    assert_eq!(
        rule_of(
            g.release_with_note(&bob(), ("town", "p"), &token)
                .unwrap_err()
        ),
        "canary"
    );
    assert_eq!(state(&g, "town"), None);
}

#[test]
fn unauthorized_canary_tries_still_stop_the_member() {
    let (g, token) = planted();
    g.admin_remove_member(&admin(), "town", "bob").unwrap();
    for _ in 0..5 {
        assert_eq!(
            rule_of(g.post(&bob(), "town", &token).unwrap_err()),
            "canary"
        );
    }
    assert_eq!(
        rule_of(g.post(&bob(), "other", "innocent").unwrap_err()),
        "breaker"
    );
}

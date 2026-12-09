//! #2442: the `tripwire` rows of hits that pause nothing are bounded, and what is left out is counted in the store.
//! #2518: a canary message alone does not make a name that no one used count as an existing room.

use super::*;
use crate::store::PolicyStore;

/// A private room `vault` with a planted canary that bob may read; returns the canary's token.
fn planted() -> (Gateway<SpyStore>, String) {
    let g = open();
    g.admin_set_clearance(&admin(), "bob", "private").unwrap();
    g.admin_set_room_label(&admin(), "vault", "private")
        .unwrap();
    let body = g.store.tail("vault", 0, 10).unwrap()[0].body.clone();
    let token = body.rsplit(' ').next().unwrap().to_string();
    (g, token)
}

fn timed_planted() -> (Gateway<SpyStore>, Rc<std::cell::Cell<i64>>, String) {
    let (g, t) = timed();
    g.admin_set_clearance(&admin(), "bob", "private").unwrap();
    g.admin_set_room_label(&admin(), "vault", "private")
        .unwrap();
    let body = g.store.tail("vault", 0, 10).unwrap()[0].body.clone();
    let token = body.rsplit(' ').next().unwrap().to_string();
    (g, t, token)
}

fn rows(g: &Gateway<SpyStore>, action: &str) -> Vec<crate::domain::AuditRecord> {
    g.admin_audit(&admin(), 500)
        .unwrap()
        .into_iter()
        .filter(|a| a.action == action)
        .collect()
}

/// `who` is removed from `room`, so the hit pauses nothing.
fn bar(g: &Gateway<SpyStore>, who: &str, room: &str) {
    if g.store.head(room).unwrap() == 0 {
        g.post(&alice(), room, "hello").unwrap();
    }
    g.admin_remove_member(&admin(), room, who).unwrap();
}

fn hit_town(g: &Gateway<SpyStore>, who: &Principal, room: &str, token: &str) {
    assert_eq!(rule_of(g.post(who, room, token).unwrap_err()), "canary");
}

#[test]
fn a_loop_of_hits_by_one_member_in_one_room_keeps_one_row_a_minute_and_counts_the_rest() {
    let (g, token) = planted();
    bar(&g, "bob", "town");
    for _ in 0..20 {
        hit_town(&g, &bob(), "town", &token);
    }
    let trips = rows(&g, "tripwire");
    assert_eq!(trips.len(), 1, "{trips:?}");
    let counted = rows(&g, "tripwire-throttled");
    assert_eq!(counted.len(), 1, "{counted:?}");
    assert_eq!(counted[0].detail, "19 tripwire hits not recorded");
    assert!(!format!("{trips:?}{counted:?}").contains(&token));
}

#[test]
fn another_member_or_another_room_has_its_own_row() {
    let (g, token) = planted();
    g.admin_set_clearance(&admin(), "carol", "private").unwrap();
    for room in ["a", "b"] {
        bar(&g, "bob", room);
    }
    bar(&g, "carol", "a");
    let carol = Principal::unattributed("carol");
    hit_town(&g, &bob(), "a", &token);
    hit_town(&g, &bob(), "a", &token);
    hit_town(&g, &bob(), "b", &token);
    hit_town(&g, &carol, "a", &token);
    let trips = rows(&g, "tripwire");
    assert_eq!(trips.len(), 3, "{trips:?}");
    assert_eq!(
        rows(&g, "tripwire-throttled")[0].detail,
        "1 tripwire hits not recorded"
    );
}

#[test]
fn no_more_than_eight_rows_in_a_minute_and_the_count_covers_the_rest() {
    let (g, token) = planted();
    for i in 0..12 {
        let room = format!("room{i}");
        bar(&g, "bob", &room);
        hit_town(&g, &bob(), &room, &token);
    }
    assert_eq!(rows(&g, "tripwire").len(), 8);
    let counted = rows(&g, "tripwire-throttled");
    assert_eq!(counted.len(), 1, "{counted:?}");
    assert_eq!(counted[0].detail, "4 tripwire hits not recorded");
}

#[test]
fn a_hit_that_pauses_a_room_keeps_its_row_when_the_minute_is_full() {
    let (g, token) = planted();
    for i in 0..12 {
        let room = format!("room{i}");
        bar(&g, "bob", &room);
        hit_town(&g, &bob(), &room, &token);
    }
    let carol = Principal::unattributed("carol");
    g.admin_set_clearance(&admin(), "carol", "private").unwrap();
    g.join(&carol, "open").unwrap();
    hit_town(&g, &carol, "open", &token);
    assert_eq!(
        g.store.room_state("open").unwrap().as_deref(),
        Some("tripped")
    );
    let trips = rows(&g, "tripwire");
    assert_eq!(trips.len(), 9, "{trips:?}");
    assert!(
        trips
            .iter()
            .any(|t| t.target == "open" && !t.detail.contains("not paused"))
    );
}

#[test]
fn the_budget_comes_back_after_a_minute_and_the_refusal_is_the_same() {
    let (g, t, token) = timed_planted();
    bar(&g, "bob", "town");
    for _ in 0..3 {
        hit_town(&g, &bob(), "town", &token);
    }
    assert_eq!(rows(&g, "tripwire").len(), 1);
    t.set(t.get() + 61);
    hit_town(&g, &bob(), "town", &token);
    assert_eq!(rows(&g, "tripwire").len(), 2);
    // two minutes, two summary rows, each with its own count
    let counted = rows(&g, "tripwire-throttled");
    assert_eq!(counted.len(), 1, "{counted:?}");
    assert_eq!(counted[0].detail, "2 tripwire hits not recorded");
}

#[test]
fn a_refused_hit_still_counts_for_the_breaker_when_its_row_is_left_out() {
    let (g, token) = planted();
    bar(&g, "bob", "town");
    for _ in 0..8 {
        hit_town(&g, &bob(), "town", &token);
    }
    assert_eq!(
        rule_of(g.post(&bob(), "town", "hi").unwrap_err()),
        "breaker"
    );
}

// #2518

/// Rooms are granted only: alice holds the capability, bob does not; `vault` is labelled (a canary is planted) before
/// anyone used the name.
fn labelled_unused() -> Gateway<SpyStore> {
    let g = open();
    g.admin_set_room_creation_granted(&admin(), true).unwrap();
    g.admin_grant_room_capability(&admin(), "alice", true)
        .unwrap();
    for m in ["alice", "bob"] {
        g.admin_set_clearance(&admin(), m, "private").unwrap();
    }
    g.admin_set_room_label(&admin(), "vault", "private")
        .unwrap();
    assert_eq!(g.store.head("vault").unwrap(), 1, "the canary message");
    g
}

#[test]
fn a_canary_message_alone_does_not_make_the_room_exist_for_the_next_member() {
    let g = labelled_unused();
    assert_eq!(
        rule_of(g.join(&bob(), "vault").unwrap_err()),
        "room-capability"
    );
    assert_eq!(
        rule_of(g.post(&bob(), "vault", "hi").unwrap_err()),
        "room-capability"
    );
    assert!(
        g.who(&alice(), "vault")
            .unwrap()
            .iter()
            .all(|m| m.name == "canary")
    );
}

#[test]
fn the_first_member_with_the_capability_creates_the_room_and_is_its_grantor() {
    let g = labelled_unused();
    g.store
        .policy_set("room-clear:vault:carol", Some("private"), 1)
        .unwrap();
    g.post(&alice(), "vault", "hi").unwrap();
    let made: Vec<_> = rows(&g, "create-room")
        .into_iter()
        .filter(|a| a.target == "vault")
        .collect();
    assert_eq!(made.len(), 1, "{made:?}");
    assert!(made[0].detail.contains("alice"));
    assert_eq!(
        g.store.policy_get("grantor:vault").unwrap().as_deref(),
        Some("alice")
    );
    assert_eq!(
        g.store.policy_get("room-clear:vault:carol").unwrap(),
        None,
        "a grant of an older room of that name does not carry over (#2339)"
    );
    // now the room exists: bob only uses it
    g.join(&bob(), "vault").unwrap();
    assert_eq!(rows(&g, "create-room").len(), 1);
}

#[test]
fn a_room_with_a_real_message_or_a_member_is_not_new() {
    let g = open();
    g.admin_set_clearance(&admin(), "alice", "private").unwrap();
    g.admin_set_room_label(&admin(), "vault", "private")
        .unwrap();
    g.join(&alice(), "vault").unwrap();
    g.post(&alice(), "vault", "hi").unwrap();
    assert!(!g.is_new_room("vault").unwrap());
}

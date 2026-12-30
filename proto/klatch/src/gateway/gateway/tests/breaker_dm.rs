//! A refused read of a direct message room does not count toward the circuit breaker (#3450): a saved command that
//! still carries an old member name is a mistake, not a probe. The read stays refused and recorded. The `breaker`
//! refusal names what was counted and how to clear it.

use super::*;

fn reason_of(e: Error) -> String {
    match e {
        Error::Refused { rule, reason } => {
            assert_eq!(rule, "breaker");
            reason
        }
        other => panic!("not a refusal: {other}"),
    }
}

/// The direct message of alice and carol, which bob is no part of.
fn with_a_direct_message() -> (Gateway<SpyStore>, String) {
    let g = open();
    let (room, _) = g.dm(&alice(), "carol", "between us", None).unwrap();
    (g, room)
}

/// Every read of a direct message that is not bob's: of another pair, and of a name no pair has.
fn read_them(g: &Gateway<SpyStore>, room: &str) {
    for _ in 0..3 {
        assert_eq!(
            rule_of(g.read(&bob(), room, false).unwrap_err()),
            "dm-members"
        );
        assert_eq!(
            rule_of(g.read(&bob(), room, true).unwrap_err()),
            "dm-members"
        );
        assert_eq!(
            rule_of(g.tail(&bob(), room, (0, 10)).unwrap_err()),
            "dm-members"
        );
        assert_eq!(rule_of(g.head(&bob(), room).unwrap_err()), "dm-members");
        assert_eq!(
            rule_of(g.read(&bob(), "dm.alice.oldbob", false).unwrap_err()),
            "dm-reserved"
        );
    }
}

#[test]
fn refused_reads_of_direct_messages_do_not_stop_a_member_and_are_each_recorded() {
    let (g, room) = with_a_direct_message();
    read_them(&g, &room);
    g.post(&bob(), "town", "still here").unwrap();
    let kept = g.my_refusals(&bob(), 100).unwrap();
    assert_eq!(kept.len(), 15, "{kept:?}");
}

#[test]
fn a_refused_write_to_another_pairs_direct_message_still_counts() {
    let (g, room) = with_a_direct_message();
    for _ in 0..5 {
        assert_eq!(
            rule_of(g.post(&bob(), &room, "in").unwrap_err()),
            "dm-members"
        );
    }
    assert_eq!(rule_of(g.post(&bob(), "town", "x").unwrap_err()), "breaker");
}

#[test]
fn a_refused_read_under_another_safety_rule_still_counts() {
    let g = open();
    g.admin_set_room_label(&admin(), "vault", "private")
        .unwrap();
    for _ in 0..5 {
        assert_eq!(
            rule_of(g.read(&bob(), "vault", false).unwrap_err()),
            "clearance"
        );
    }
    assert_eq!(rule_of(g.post(&bob(), "town", "x").unwrap_err()), "breaker");
}

#[test]
fn the_breaker_refusal_names_what_was_counted_and_how_to_clear_it() {
    let (g, room) = with_a_direct_message();
    g.admin_set_room_label(&admin(), "vault", "private")
        .unwrap();
    read_them(&g, &room);
    for _ in 0..3 {
        g.post(&bob(), "vault", "x").unwrap_err();
    }
    for _ in 0..2 {
        g.post(&bob(), &room, "x").unwrap_err();
    }
    let reason = reason_of(g.post(&bob(), "town", "x").unwrap_err());
    for part in [
        "5 refused calls",
        "clearance on post x3",
        "dm-members on post x2",
        "klatch admin allow bob --all-rooms",
        "klatch refusals",
    ] {
        assert!(reason.contains(part), "{part}: {reason}");
    }
    assert!(!reason.contains(" on read"), "{reason}");
}

/// The rows a full refusal window keeps for the breaker (#2343) are not used up by reads it does not count.
#[test]
fn direct_message_reads_do_not_blind_the_breaker_while_the_refusal_window_is_full() {
    let (g, room) = with_a_direct_message();
    g.admin_set_room_label(&admin(), "vault", "private")
        .unwrap();
    g.admin_close_room(&admin(), "shut", true).unwrap();
    for _ in 0..1_000 {
        g.post(&alice(), "shut", "again").unwrap_err();
    }
    read_them(&g, &room);
    for _ in 0..5 {
        g.post(&bob(), "vault", "probe").unwrap_err();
    }
    assert_eq!(rule_of(g.post(&bob(), "town", "x").unwrap_err()), "breaker");
}

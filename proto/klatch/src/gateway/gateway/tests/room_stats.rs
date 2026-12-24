//! #3058, tier 2: a member of a room reads that room's counts. A member can already read every message of the room, so
//! the rule is membership; a non-member learns nothing, a direct message room is never in a third member's output, and
//! no message text reaches the numbers.

use super::*;

fn carol() -> Principal {
    Principal::unattributed("carol")
}

fn busy_lobby() -> Gateway<SpyStore> {
    let (g, _) = timed();
    g.join(&alice(), "lobby").unwrap();
    g.join(&bob(), "lobby").unwrap();
    g.post(&alice(), "lobby", "first from alice").unwrap();
    g.post(&alice(), "lobby", "second from alice").unwrap();
    g.post(&bob(), "lobby", "one from bob").unwrap();
    g.post(&alice(), "lobby", "seeking: a slugify helper")
        .unwrap();
    g
}

#[test]
fn a_member_reads_the_counts_of_its_room() {
    let g = busy_lobby();
    let s = g.room_stats(&bob(), "lobby").unwrap();
    assert_eq!(s.room, "lobby");
    assert_eq!(s.messages, 4);
    assert_eq!(s.senders, 2);
    assert_eq!(
        s.senders_top,
        vec![("alice".to_string(), 3), ("bob".to_string(), 1)]
    );
    assert_eq!(s.asks_created, 1);
    assert_eq!(s.asks_answered, 0);
}

#[test]
fn a_member_who_never_posted_is_counted_as_silent() {
    let g = busy_lobby();
    g.join(&carol(), "lobby").unwrap();
    let s = g.room_stats(&alice(), "lobby").unwrap();
    assert_eq!(s.members, 3);
    assert_eq!(s.never_posted, 1);
}

#[test]
fn a_non_member_is_refused_and_the_refusal_names_nothing() {
    let g = busy_lobby();
    let err = format!("{:?}", g.room_stats(&carol(), "lobby").unwrap_err());
    for leak in ["alice", "bob", "first from alice", "4"] {
        assert!(!err.contains(leak), "the refusal leaked {leak:?}: {err}");
    }
    assert!(is_refused(g.room_stats(&carol(), "lobby")));
}

#[test]
fn a_member_asking_about_another_room_is_refused() {
    let g = busy_lobby();
    g.join(&carol(), "other").unwrap();
    assert!(is_refused(g.room_stats(&carol(), "lobby")));
    assert!(g.room_stats(&carol(), "other").is_ok());
}

#[test]
fn a_direct_message_room_is_never_readable_by_a_third_member() {
    let (g, _) = timed();
    g.join(&carol(), "lobby").unwrap();
    let (room, _) = g.dm(&alice(), "bob", "private words", None).unwrap();
    assert!(g.room_stats(&alice(), &room).is_ok());
    assert!(g.room_stats(&bob(), &room).is_ok());
    assert!(is_refused(g.room_stats(&carol(), &room)));
}

#[test]
fn the_numbers_carry_no_message_text() {
    let (g, _) = timed();
    g.join(&alice(), "lobby").unwrap();
    g.post(&alice(), "lobby", "MARKER-3058-body").unwrap();
    g.post(&alice(), "lobby", "seeking: MARKER-3058-ask")
        .unwrap();
    g.claim(
        &alice(),
        "lobby",
        &ClaimSpec::new("src/lib.rs", 600, "MARKER-3058-note"),
    )
    .unwrap();
    let s = g.room_stats(&alice(), "lobby").unwrap();
    let all = format!("{:?}\n{}\n{}", s, s.to_text(), s.to_json());
    assert!(
        !all.contains("MARKER-3058"),
        "text reached the counts: {all}"
    );
}

#[test]
fn it_reads_without_moving_the_cursor() {
    let g = busy_lobby();
    let before = g.read(&bob(), "lobby", false).unwrap().len();
    g.room_stats(&bob(), "lobby").unwrap();
    assert_eq!(g.read(&bob(), "lobby", false).unwrap().len(), before);
}

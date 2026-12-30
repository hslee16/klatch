//! Carrying a read cursor across a migration or a restore (#1579). Cursors are the only member state that is carried:
//! claims and asks expire by TTL and are not restored.

use super::*;
use crate::domain::{Attribution, MemberInfo, NEVER_SEEN, Receipt, last_seen_phrase, receipt_of};
use crate::store::ImportStore;

fn source_message(id: &str, seq: i64) -> Message {
    Message {
        id: id.to_string(),
        seq,
        sender: "bob".to_string(),
        attribution: Attribution::Verified,
        label: "internal".to_string(),
        body: format!("body {seq}"),
        ts: 5,
        kind: None,
        payload: None,
        advisory: false,
        directive: false,
        scope: None,
        refs: Vec::new(),
    }
}

fn two_messages(s: &SqliteStore) {
    s.import_message("r", &source_message("A1", 1)).unwrap();
    s.import_message("r", &source_message("A2", 2)).unwrap();
}

fn cursor_of(s: &SqliteStore, room: &str, member: &str) -> Option<i64> {
    s.conn
        .query_row(
            "SELECT last_seq FROM members WHERE room=?1 AND name=?2",
            [room, member],
            |r| r.get(0),
        )
        .ok()
}

#[test]
fn an_imported_cursor_makes_the_member_read_only_what_follows_it() {
    let s = store();
    two_messages(&s);
    s.import_cursor("r", "carol", 1, 100).unwrap();
    assert_eq!(cursor_of(&s, "r", "carol"), Some(1));
    let unread = s.read(Seat::new("r", "carol"), true, 101).unwrap();
    assert_eq!(unread.iter().map(|m| m.seq).collect::<Vec<_>>(), vec![2]);
}

#[test]
fn a_cursor_past_the_last_imported_message_is_refused_and_nothing_is_written() {
    let s = store();
    two_messages(&s);
    assert!(matches!(
        s.import_cursor("r", "carol", 3, 100),
        Err(Error::Invalid(_))
    ));
    assert_eq!(cursor_of(&s, "r", "carol"), None);
    // a room whose messages are not imported yet: the cursor cannot be taken first
    assert!(matches!(
        s.import_cursor("empty", "carol", 1, 100),
        Err(Error::Invalid(_))
    ));
    assert!(s.members("empty").unwrap().is_empty());
}

#[test]
fn a_negative_cursor_or_a_bad_member_name_is_refused() {
    let s = store();
    two_messages(&s);
    assert!(matches!(
        s.import_cursor("r", "carol", -1, 100),
        Err(Error::Invalid(_))
    ));
    for name in ["", "has space", "semi;colon"] {
        assert!(matches!(
            s.import_cursor("r", name, 1, 100),
            Err(Error::Invalid(_))
        ));
    }
    assert!(s.members("r").unwrap().is_empty());
}

#[test]
fn a_cursor_import_is_idempotent_and_never_moves_a_cursor_back() {
    let s = store();
    two_messages(&s);
    s.import_cursor("r", "carol", 2, 100).unwrap();
    s.import_cursor("r", "carol", 2, 100).unwrap();
    s.import_cursor("r", "carol", 1, 200).unwrap();
    assert_eq!(cursor_of(&s, "r", "carol"), Some(2));
    assert_eq!(s.members("r").unwrap().len(), 1);
}

#[test]
fn a_cursor_import_never_lowers_a_cursor_the_member_already_earned() {
    let s = store();
    two_messages(&s);
    s.read(Seat::new("r", "carol"), true, 50).unwrap();
    s.import_cursor("r", "carol", 0, 100).unwrap();
    assert_eq!(cursor_of(&s, "r", "carol"), Some(2));
}

#[test]
fn a_cursor_import_carries_no_claims_and_adds_no_message() {
    let s = store();
    two_messages(&s);
    s.import_cursor("r", "carol", 2, 100).unwrap();
    assert!(s.claims("r", 101).unwrap().is_empty());
    assert_eq!(s.head("r").unwrap(), 2);
}

fn member_of(s: &SqliteStore, name: &str) -> Option<MemberInfo> {
    s.members("r").unwrap().into_iter().find(|m| m.name == name)
}

// #2423: a restored seat ran nothing, so it has no last-seen time.
#[test]
fn a_restored_seat_is_never_seen_and_joined_at_the_restore_time() {
    let s = store();
    two_messages(&s);
    s.import_cursor("r", "carol", 1, 100).unwrap();
    let carol = member_of(&s, "carol").unwrap();
    assert_eq!((carol.joined, carol.last_seen), (100, NEVER_SEEN));
    assert_eq!(
        last_seen_phrase(carol.last_seen, 105),
        "never seen in this room"
    );
    let later = Message {
        ts: 200,
        ..source_message("A3", 3)
    };
    assert_eq!(receipt_of(&carol, &later, 205), Some(Receipt::NeverSeen));
}

#[test]
fn a_restored_member_is_seen_once_it_runs_something() {
    let s = store();
    two_messages(&s);
    s.import_cursor("r", "carol", 1, 100).unwrap();
    s.read(Seat::new("r", "carol"), true, 150).unwrap();
    assert_eq!(member_of(&s, "carol").unwrap().last_seen, 150);
}

#[test]
fn a_cursor_import_does_not_move_the_last_seen_of_a_seat_that_has_one() {
    let s = store();
    two_messages(&s);
    s.join("r", "carol", 50).unwrap();
    s.import_cursor("r", "carol", 2, 100).unwrap();
    let carol = member_of(&s, "carol").unwrap();
    assert_eq!((carol.joined, carol.last_seen), (50, 50));
}

#[test]
fn pruning_ages_a_restored_seat_from_the_restore_time() {
    let s = store();
    two_messages(&s);
    s.import_cursor("r", "carol", 2, 1_000).unwrap();
    assert_eq!(s.prune_members(500, 1_400).unwrap(), 0);
    assert!(member_of(&s, "carol").is_some());
    assert_eq!(s.prune_members(500, 1_600).unwrap(), 1);
    assert!(member_of(&s, "carol").is_none());
}

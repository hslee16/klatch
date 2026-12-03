//! Carrying a read cursor across a migration or a restore (#1579). Cursors are the only member state that is carried:
//! claims and asks expire by TTL and are not restored.

use super::*;
use crate::domain::Attribution;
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

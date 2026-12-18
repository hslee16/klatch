//! The delivery attempts table (#2769): rows once, closing rows, the cursors a fold needs.
use super::*;
use crate::domain::Attribution;
use crate::domain::delivery::AttemptRow;
use crate::store::MemberStore;

fn row(seq: i64, recipient: &str, attempt: i64, path: &str, outcome: &str) -> AttemptRow {
    AttemptRow {
        room: "dm.a.b".into(),
        seq,
        recipient: recipient.into(),
        attempt,
        ts: 100 + attempt,
        path: path.into(),
        outcome: outcome.into(),
        told: false,
    }
}

fn posted(s: &SqliteStore) {
    s.join("dm.a.b", "a", 1).unwrap();
    s.join("dm.a.b", "b", 1).unwrap();
    let m = NewMessage::new(("dm.a.b", "a"), Attribution::Verified, "internal", "hello");
    s.post_as(&m, 5).unwrap();
}

#[test]
fn a_store_with_no_rows_reads_as_nothing_tracked() {
    let s = store();
    assert!(s.attempts_of("dm.a.b", 1, "b").unwrap().is_empty());
    assert_eq!(s.last_wake_attempt("b", ("x", 0)).unwrap(), None);
    assert!(s.untold_attempts("dm.a.b", "a").unwrap().is_empty());
}

#[test]
fn a_rung_is_written_once_however_many_checks_run() {
    let s = store();
    assert!(
        s.record_attempt(&row(1, "b", 1, "watcher", "tried"))
            .unwrap()
    );
    assert!(
        !s.record_attempt(&row(1, "b", 1, "watcher", "tried"))
            .unwrap(),
        "the second check of the same rung writes nothing"
    );
    assert_eq!(s.attempts_of("dm.a.b", 1, "b").unwrap().len(), 1);
    assert!(
        s.record_attempt(&row(1, "b", 2, "watcher", "tried"))
            .unwrap()
    );
    let rows = s.attempts_of("dm.a.b", 1, "b").unwrap();
    assert_eq!(
        rows.iter().map(|r| r.attempt).collect::<Vec<_>>(),
        vec![1, 2]
    );
}

#[test]
fn the_latest_wake_attempt_ignores_hook_and_skipped_rows() {
    let s = store();
    s.record_attempt(&row(1, "b", 1, "hook", "tried")).unwrap();
    s.record_attempt(&row(1, "b", 2, "watcher", "skipped:late"))
        .unwrap();
    assert_eq!(s.last_wake_attempt("b", ("x", 0)).unwrap(), None);
    s.record_attempt(&row(1, "b", 3, "watcher", "tried"))
        .unwrap();
    assert_eq!(s.last_wake_attempt("b", ("x", 0)).unwrap(), Some(103));
    assert_eq!(s.last_wake_attempt("a", ("x", 0)).unwrap(), None);
    assert_eq!(
        s.last_wake_attempt("b", ("dm.a.b", 1)).unwrap(),
        None,
        "the rungs of the message itself are not the spacing"
    );
}

#[test]
fn the_sender_is_told_a_resolution_once_and_the_recipient_a_hook_rung_once() {
    let s = store();
    posted(&s);
    s.record_attempt(&row(1, "b", 2, "hook", "tried")).unwrap();
    s.record_attempt(&row(1, "b", 4, "none", "resolved:unreached:no-path:dm"))
        .unwrap();
    s.record_attempt(&row(1, "b", 3, "hook", "skipped:late"))
        .unwrap();
    let to_sender = s.untold_attempts("dm.a.b", "a").unwrap();
    assert_eq!(to_sender.len(), 1);
    assert_eq!(to_sender[0].0.attempt, 4);
    let to_recipient = s.untold_attempts("dm.a.b", "b").unwrap();
    assert_eq!(to_recipient.len(), 1);
    assert_eq!(to_recipient[0].0.attempt, 2);
    assert_eq!((to_recipient[0].1.as_str(), to_recipient[0].2), ("a", 5));
    s.mark_attempt_told(&to_sender[0].0).unwrap();
    s.mark_attempt_told(&to_recipient[0].0).unwrap();
    assert!(s.untold_attempts("dm.a.b", "a").unwrap().is_empty());
    assert!(s.untold_attempts("dm.a.b", "b").unwrap().is_empty());
}

#[test]
fn a_third_member_is_told_nothing_of_a_dm() {
    let s = store();
    posted(&s);
    s.record_attempt(&row(1, "b", 4, "none", "resolved:unreached:no-path:dm"))
        .unwrap();
    assert!(s.untold_attempts("dm.a.b", "c").unwrap().is_empty());
}

#[test]
fn the_candidates_are_dms_questions_and_mentions_in_the_window_and_not_chatter() {
    let s = store();
    for (room, body, ts) in [
        ("dm.a.b", "private", 10),
        ("lobby", "plain chatter", 10),
        ("lobby", "question: who?", 10),
        ("lobby", "hello @b", 10),
        ("lobby", "hello @b again, too old", 1),
        ("lobby", "hello @b too new", 500),
    ] {
        s.join(room, "a", 1).unwrap();
        let m = NewMessage::new((room, "a"), Attribution::Verified, "internal", body);
        s.post_as(&m, ts).unwrap();
    }
    let got = s.tracking_candidates(5, 100, 50).unwrap();
    let bodies: Vec<&str> = got.iter().map(|(_, m)| m.body.as_str()).collect();
    assert_eq!(bodies.len(), 3, "{bodies:?}");
    for want in ["private", "question: who?", "hello @b"] {
        assert!(bodies.contains(&want), "{bodies:?}");
    }
}

#[test]
fn a_reply_word_is_a_candidate_without_an_at_sign_and_a_line_that_only_looks_like_one_is_not() {
    let s = store();
    s.join("lobby", "a", 1).unwrap();
    let post = |body: &str| {
        let m = NewMessage::new(("lobby", "a"), Attribution::Verified, "internal", body);
        s.post_as(&m, 10).unwrap();
    };
    let replies: Vec<String> = crate::domain::delivery::SETTLING_PREFIXES
        .iter()
        .map(|p| format!("{p}7: x"))
        .collect();
    replies.iter().for_each(|b| post(b));
    for body in [
        "answer to the thread",
        "closed the laptop",
        "failed again",
        "see answer to #7:",
    ] {
        post(body);
    }
    let got = s.tracking_candidates(5, 100, 50).unwrap();
    let mut bodies: Vec<String> = got.into_iter().map(|(_, m)| m.body).collect();
    bodies.sort();
    let mut want = replies.clone();
    want.sort();
    assert_eq!(bodies, want);
}

#[test]
fn the_wait_cursor_is_kept_apart_from_the_wake_cursor_and_a_rewind_only_goes_back() {
    let s = store();
    s.join("r", "b", 1).unwrap();
    s.write(
        "UPDATE members SET wait_seq=3, wake_seq=9 WHERE room='r' AND name='b'",
        [],
    )
    .unwrap();
    assert_eq!(s.wait_cursors("r").unwrap(), vec![("b".to_string(), 3)]);
    s.rewind_wake("r", "b", 5).unwrap();
    let wake: i64 = s
        .conn
        .query_row(
            "SELECT wake_seq FROM members WHERE room='r' AND name='b'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(wake, 4);
    s.rewind_wake("r", "b", 8).unwrap();
    let wake: i64 = s
        .conn
        .query_row(
            "SELECT wake_seq FROM members WHERE room='r' AND name='b'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(wake, 4, "a later rewind never moves the cursor forward");
}

fn post_from(s: &SqliteStore, room: &str, sender: &str, body: &str, ts: i64) {
    s.join(room, sender, 1).unwrap();
    let m = NewMessage::new((room, sender), Attribution::Verified, "internal", body);
    s.post_as(&m, ts).unwrap();
}

#[test]
fn a_tracking_is_open_from_its_first_row_until_its_closing_row_and_counts_per_pair() {
    let s = store();
    for _ in 0..3 {
        post_from(&s, "dm.a.b", "a", "hi", 5);
    }
    post_from(&s, "dm.a.b", "b", "reply", 5);
    assert_eq!(s.open_tracked_from("a", "b").unwrap(), 0, "no rows yet");
    for seq in 1..=3 {
        s.record_attempt(&row(seq, "b", 1, "watcher", "tried"))
            .unwrap();
    }
    s.record_attempt(&row(4, "a", 1, "watcher", "tried"))
        .unwrap();
    assert_eq!(s.open_tracked_from("a", "b").unwrap(), 3);
    assert_eq!(
        s.open_tracked_from("b", "a").unwrap(),
        1,
        "the other direction is its own pair"
    );
    s.record_attempt(&row(2, "b", 4, "none", "closed:read"))
        .unwrap();
    assert_eq!(
        s.open_tracked_from("a", "b").unwrap(),
        2,
        "closed ones free a slot"
    );
    assert_eq!(s.open_tracked_from("a", "c").unwrap(), 0);
}

#[test]
fn pruning_deletes_a_tracking_whose_newest_row_is_older_than_the_cutoff_and_keeps_the_rest() {
    let s = store();
    posted(&s);
    post_from(&s, "dm.a.b", "a", "second", 6);
    // message 1: rows at 101 and 104; message 2: a row at 102 and one at 200 (its newest)
    s.record_attempt(&row(1, "b", 1, "watcher", "tried"))
        .unwrap();
    s.record_attempt(&row(1, "b", 4, "none", "closed:read"))
        .unwrap();
    s.record_attempt(&row(2, "b", 1, "watcher", "tried"))
        .unwrap();
    let mut late = row(2, "b", 2, "watcher", "tried");
    late.ts = 200;
    s.record_attempt(&late).unwrap();
    assert_eq!(s.prune_attempts(100).unwrap(), 0, "nothing is older");
    assert_eq!(s.prune_attempts(150).unwrap(), 2, "message 1 goes whole");
    assert!(s.attempts_of("dm.a.b", 1, "b").unwrap().is_empty());
    assert_eq!(
        s.attempts_of("dm.a.b", 2, "b").unwrap().len(),
        2,
        "a tracking with a newer row is kept whole"
    );
}

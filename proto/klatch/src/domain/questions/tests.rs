use super::*;
use crate::domain::Attribution;

fn msg(seq: i64, sender: &str, body: &str, ts: i64) -> Message {
    Message {
        id: format!("id{seq}"),
        seq,
        sender: sender.into(),
        attribution: Attribution::Unattributed,
        label: "public".into(),
        body: body.into(),
        ts,
        kind: None,
        payload: None,
        advisory: false,
        directive: false,
        scope: None,
        refs: Vec::new(),
    }
}

#[test]
fn the_body_round_trips_through_the_parser() {
    let body = question_body(Some("bob"), Some("db.schema"), "which index?");
    assert_eq!(body, "question: @bob topic:db.schema which index?");
    let q = parse_question(&body).unwrap();
    assert_eq!(q.to.as_deref(), Some("bob"));
    assert_eq!(q.topic.as_deref(), Some("db.schema"));
    assert_eq!(q.text, "which index?");
    assert_eq!(question_body(None, None, "why?"), "question: why?");
    let plain = parse_question("question: why?").unwrap();
    assert_eq!(
        (plain.to, plain.topic, plain.text.as_str()),
        (None, None, "why?")
    );
}

#[test]
fn only_the_word_at_the_start_is_a_question() {
    assert!(is_question("question: why?"));
    assert!(!is_question("a question: why?"));
    assert!(!is_question("seeking: x"));
    assert!(parse_question("hello").is_none());
}

#[test]
fn a_topic_must_be_one_short_word_of_the_allowed_characters() {
    assert_eq!(parse_question("question: topic:BAD x").unwrap().topic, None);
    let long = format!("question: topic:{} x", "a".repeat(33));
    assert_eq!(parse_question(&long).unwrap().topic, None);
}

#[test]
fn a_question_opens_and_an_answer_or_a_close_ends_it() {
    let q = msg(1, "ann", "question: which index?", 100);
    assert_eq!(
        open_questions(std::slice::from_ref(&q), 110, false).len(),
        1
    );
    let answered = [q.clone(), msg(2, "bob", "answer to #1: the b-tree", 120)];
    assert!(open_questions(&answered, 130, false).is_empty());
    let closed = [q.clone(), msg(2, "ann", "closed #1", 120)];
    assert!(open_questions(&closed, 130, false).is_empty());
    let closed_ok = [q.clone(), msg(2, "ann", "closed #1 ok", 120)];
    assert!(open_questions(&closed_ok, 130, false).is_empty());
}

#[test]
fn the_askers_own_answer_or_someone_elses_close_does_not_end_it() {
    let q = msg(1, "ann", "question: x?", 100);
    let own = [q.clone(), msg(2, "ann", "answer to #1: me", 110)];
    assert_eq!(open_questions(&own, 120, false).len(), 1);
    let other = [q, msg(2, "bob", "closed #1", 110)];
    assert_eq!(open_questions(&other, 120, false).len(), 1);
}

#[test]
fn an_answer_posted_before_the_question_stays_text() {
    let m = [
        msg(1, "bob", "answer to #2: early", 90),
        msg(2, "ann", "question: x?", 100),
    ];
    assert_eq!(open_questions(&m, 110, false).len(), 1);
}

#[test]
fn need_info_on_a_question_stays_an_ordinary_message() {
    let m = [
        msg(1, "ann", "question: x?", 100),
        msg(2, "bob", "need-info #1: which?", 110),
        msg(3, "bob", "declined #1 busy: no", 111),
    ];
    assert_eq!(open_questions(&m, 120, false).len(), 1);
}

#[test]
fn a_question_is_unanswered_after_ten_minutes_and_not_before() {
    let m = [msg(1, "ann", "question: x?", 1000)];
    let at = |now| open_questions(&m, now, false)[0].unanswered(now);
    assert!(!at(1000 + QUESTION_QUIET_SECS - 1));
    assert!(at(1000 + QUESTION_QUIET_SECS));
}

#[test]
fn a_question_older_than_a_day_leaves_the_open_list_but_not_the_full_one() {
    let m = [msg(1, "ann", "question: x?", 1000)];
    assert_eq!(
        open_questions(&m, 1000 + QUESTION_OPEN_SECS - 1, false).len(),
        1
    );
    assert!(open_questions(&m, 1000 + QUESTION_OPEN_SECS, false).is_empty());
    assert_eq!(open_questions(&m, 1000 + QUESTION_OPEN_SECS, true).len(), 1);
}

#[test]
fn the_fields_come_from_the_body() {
    let m = [msg(4, "ann", "question: @bob topic:db which index?", 100)];
    let q = &open_questions(&m, 110, false)[0];
    assert_eq!((q.seq, q.sender.as_str(), q.ts), (4, "ann", 100));
    assert_eq!(q.to.as_deref(), Some("bob"));
    assert_eq!(q.topic.as_deref(), Some("db"));
    assert_eq!(q.text, "which index?");
}

#[test]
fn promotion_by_the_asker_or_the_addressee_ends_the_open_question() {
    let q = msg(1, "ann", "question: @bob how do we ship?", 100);
    let by_asker = [
        q.clone(),
        msg(2, "ann", "seeking: decision: ship (from question #1)", 110),
    ];
    assert!(open_questions(&by_asker, 120, false).is_empty());
    let all = open_questions(&by_asker, 120, true);
    assert_eq!(all[0].promoted_to, Some(2));
    let by_addressee = [
        q.clone(),
        msg(2, "bob", "seeking: decision: ship (from question #1)", 110),
    ];
    assert_eq!(
        open_questions(&by_addressee, 120, true)[0].promoted_to,
        Some(2)
    );
}

#[test]
fn a_promotion_by_anyone_else_or_before_the_question_does_not_count() {
    let q = msg(2, "ann", "question: @bob how do we ship?", 100);
    let other = [
        q.clone(),
        msg(3, "eve", "seeking: x (from question #2)", 110),
    ];
    assert_eq!(open_questions(&other, 120, false).len(), 1);
    let early = [msg(1, "ann", "seeking: x (from question #2)", 90), q];
    assert_eq!(open_questions(&early, 120, false).len(), 1);
}

#[test]
fn only_the_first_promotion_counts() {
    let m = [
        msg(1, "ann", "question: x?", 100),
        msg(2, "ann", "seeking: a (from question #1)", 110),
        msg(3, "ann", "seeking: b (from question #1)", 120),
    ];
    assert_eq!(open_questions(&m, 130, true)[0].promoted_to, Some(2));
}

#[test]
fn promoted_from_reads_the_marker_at_the_end_of_an_ask() {
    assert_eq!(
        promoted_from("seeking: decision: x (from question #12)"),
        Some(12)
    );
    assert_eq!(promoted_from("seeking: x"), None);
    assert_eq!(promoted_from("seeking: (from question #3) tail"), None);
    assert_eq!(promoted_from("note (from question #3)"), None);
}

fn verified(mut m: Message) -> Message {
    m.attribution = Attribution::Verified;
    m
}

#[test]
fn an_unverified_name_cannot_close_a_verified_askers_question() {
    let q = verified(msg(1, "ann", "question: x?", 100));
    let forged = [q.clone(), msg(2, "ann", "closed #1", 110)];
    assert_eq!(open_questions(&forged, 120, false).len(), 1);
    let real = [q, verified(msg(2, "ann", "closed #1", 110))];
    assert!(open_questions(&real, 120, false).is_empty());
}

#[test]
fn an_unverified_name_cannot_promote_a_verified_askers_question() {
    let q = verified(msg(1, "ann", "question: x?", 100));
    let forged = [
        q.clone(),
        msg(2, "ann", "seeking: decision: ship (from question #1)", 110),
    ];
    assert_eq!(open_questions(&forged, 120, true)[0].promoted_to, None);
    let real = [
        q,
        verified(msg(
            2,
            "ann",
            "seeking: decision: ship (from question #1)",
            110,
        )),
    ];
    assert_eq!(open_questions(&real, 120, true)[0].promoted_to, Some(2));
}

#[test]
fn an_unverified_question_is_still_closed_by_the_same_unverified_name() {
    let q = msg(1, "ann", "question: x?", 100);
    let closed = [q, msg(2, "ann", "closed #1", 110)];
    assert!(open_questions(&closed, 120, false).is_empty());
}

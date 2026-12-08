//! A word counts for an ask only when it was posted after the ask (#2380): numbers are dense per room, so the next
//! ask's number is easy to name before it exists.

use super::*;

/// An ask by `asker` at number 3 (`class` is its text), after two earlier posts, each `(sender, body)`.
fn after_early(class: &str, early: [(&str, &str); 2]) -> Vec<Message> {
    vec![
        msg(1, early[0].0, early[0].1, 1),
        msg(2, early[1].0, early[1].1, 2),
        msg(3, "asker", &format!("seeking: {class}"), 3),
    ]
}

const FILLER: (&str, &str) = ("helper", "an ordinary line");

#[test]
fn an_early_ending_word_does_not_end_the_ask() {
    for (class, sender, body) in [
        ("x", "helper", "answer to #3: here"),
        ("x", "asker", "closed #3 ok"),
        ("x", HUMAN_CLOSER, "closed #3 unresolved"),
        ("review: PR #7", "helper", "closed #3 ok"),
    ] {
        let m = after_early(class, [(sender, body), FILLER]);
        let open = open_asks(&m, &[]);
        assert_eq!(open.len(), 1, "{sender}: {body}");
        assert_eq!(open[0].seq, 3);
        assert_eq!(latest_close(&m, &m[2]), None, "{sender}: {body}");
    }
}

#[test]
fn an_early_outcome_is_not_an_outcome_of_the_ask() {
    for body in [
        "declined #3 busy: later",
        "declined #3 cannot: no",
        "failed #3: broke",
        "partial #3: half",
    ] {
        let m = after_early("x", [("helper", body), FILLER]);
        assert!(open_asks(&m, &[])[0].outcomes.is_empty(), "{body}");
    }
}

#[test]
fn an_early_need_info_does_not_make_the_ask_wait_on_its_asker() {
    let m = after_early("x", [("helper", "need-info #3: which?"), FILLER]);
    assert_eq!(open_asks(&m, &[])[0].waiting_on_asker, None);
}

#[test]
fn the_same_words_after_the_ask_still_count() {
    let mut m = after_early("x", [("helper", "answer to #3: early"), FILLER]);
    m.push(msg(4, "helper", "need-info #3: which?", 4));
    m.push(msg(5, "other", "declined #3 busy: later", 5));
    let open = open_asks(&m, &[]);
    assert_eq!(open[0].outcomes.len(), 1);
    assert!(open[0].waiting_on_asker.is_some());
    m.push(msg(6, "helper", "answer to #3: late", 6));
    assert!(open_asks(&m, &[]).is_empty());
}

use super::*;

#[test]
fn an_unanswered_ask_is_open_and_unclaimed() {
    let m = [msg(1, "asker", "seeking: slugify", 5)];
    let o = open_asks(&m, &[]);
    assert_eq!(o.len(), 1);
    assert_eq!(
        (o[0].seq, o[0].sender.as_str(), o[0].ts, o[0].claimed),
        (1, "asker", 5, false)
    );
    assert_eq!(o[0].text, "seeking: slugify");
}

#[test]
fn a_live_claim_on_ask_n_marks_it_claimed() {
    let m = [msg(4, "asker", "seeking: x", 5)];
    assert!(open_asks(&m, &[claim("ask:4")])[0].claimed);
    assert!(!open_asks(&m, &[claim("ask:5")])[0].claimed);
    assert!(!open_asks(&m, &[claim("src")])[0].claimed);
}

#[test]
fn a_reply_from_someone_else_ends_the_ask() {
    let m = [
        msg(1, "asker", "seeking: x", 5),
        msg(2, "helper", "answer to #1: here", 9),
    ];
    assert!(open_asks(&m, &[]).is_empty());
}

#[test]
fn the_askers_own_answer_to_itself_does_not_end_the_ask() {
    let m = [
        msg(1, "asker", "seeking: x", 5),
        msg(2, "asker", "answer to #1: me", 9),
    ];
    assert_eq!(open_asks(&m, &[]).len(), 1);
}

#[test]
fn the_asker_closing_ends_the_ask_but_someone_elses_close_does_not() {
    let closed = [
        msg(1, "asker", "seeking: x", 5),
        msg(2, "asker", "closed #1", 9),
    ];
    assert!(open_asks(&closed, &[]).is_empty());
    let other = [
        msg(1, "asker", "seeking: x", 5),
        msg(2, "stranger", "closed #1", 9),
    ];
    assert_eq!(open_asks(&other, &[]).len(), 1);
}

#[test]
fn a_reply_only_ends_the_ask_it_names() {
    let m = [
        msg(1, "a", "seeking: one", 1),
        msg(2, "b", "seeking: two", 2),
        msg(3, "h", "answer to #2: ok", 3),
    ];
    let o = open_asks(&m, &[]);
    assert_eq!(o.len(), 1);
    assert_eq!(o[0].seq, 1);
}

#[test]
fn non_asks_are_ignored_and_order_is_by_seq() {
    let m = [
        msg(1, "a", "hello", 1),
        msg(2, "a", "seeking: one", 2),
        msg(3, "b", "chatter", 3),
        msg(4, "b", "seeking: two", 4),
    ];
    let seqs: Vec<_> = open_asks(&m, &[]).iter().map(|a| a.seq).collect();
    assert_eq!(seqs, [2, 4]);
}

#[test]
fn outcomes_are_parsed_with_their_kind_ask_and_reason() {
    let cases = [
        (
            "declined #4 busy: on LIB-2",
            Some((OutcomeKind::Busy, 4, "on LIB-2")),
        ),
        (
            "declined #12 cannot: not my area",
            Some((OutcomeKind::Cannot, 12, "not my area")),
        ),
        (
            "failed #3: the build broke",
            Some((OutcomeKind::Failed, 3, "the build broke")),
        ),
        ("declined #4 busy:", Some((OutcomeKind::Busy, 4, ""))),
    ];
    for (text, expected) in cases {
        let expected = expected.map(|(k, n, r)| (k, n, r.to_string()));
        assert_eq!(parse_outcome(text), expected, "{text:?}");
    }
}

#[test]
fn a_malformed_outcome_is_not_parsed() {
    let cases = [
        "declined #4: no class",
        "declined #x busy: r",
        "failed #3 the build broke",
        "I declined #4 busy: r",
    ];
    for text in cases {
        assert_eq!(parse_outcome(text), None, "{text:?}");
    }
}

#[test]
fn the_asker_closing_a_review_ask_leaves_it_open_but_someone_elses_close_ends_it() {
    for body in ["closed #1", "closed #1 ok", "closed #1 unresolved"] {
        let own = [
            msg(1, "asker", "seeking: review: PR #7", 5),
            msg(2, "asker", body, 9),
        ];
        assert_eq!(open_asks(&own, &[]).len(), 1, "{body}");
        let other = [
            msg(1, "asker", "seeking: review: PR #7", 5),
            msg(2, "human", body, 9),
        ];
        assert!(open_asks(&other, &[]).is_empty(), "{body}");
    }
}

#[test]
fn other_classes_keep_asker_closes_and_ignore_a_strangers_close() {
    for class in [
        "decision: A or B?",
        "overlap: x.rs",
        "interface: f",
        "plain",
    ] {
        let text = format!("seeking: {class}");
        let own = [
            msg(1, "asker", &text, 5),
            msg(2, "asker", "closed #1 ok", 9),
        ];
        assert!(open_asks(&own, &[]).is_empty(), "{class}");
        let other = [
            msg(1, "asker", &text, 5),
            msg(2, "human", "closed #1 ok", 9),
        ];
        assert_eq!(open_asks(&other, &[]).len(), 1, "{class}");
    }
}

#[test]
fn a_review_ask_is_still_ended_by_an_answer_and_reopened_by_its_asker() {
    let m = [
        msg(1, "asker", "seeking: review: PR #7", 5),
        msg(2, "human", "answer to #1: looks good", 6),
    ];
    assert!(open_asks(&m, &[]).is_empty());
    let m = [
        msg(1, "asker", "seeking: review: PR #7", 5),
        msg(2, "human", "closed #1 ok", 6),
        msg(3, "asker", "reopen #1: pushed a fix", 7),
    ];
    assert_eq!(open_asks(&m, &[]).len(), 1);
}

#[test]
fn review_close_note_names_only_an_asker_closing_its_own_open_review_ask() {
    let ask = |seq, who: &str, text: &str| OpenAsk {
        seq,
        sender: who.into(),
        text: text.into(),
        ..OpenAsk::default()
    };
    let open = [
        ask(1, "w", "seeking: review: PR #7"),
        ask(2, "w", "seeking: decision: A?"),
    ];
    assert!(review_close_note(&open, "w", "closed #1 ok").is_some());
    assert!(review_close_note(&open, "w", "closed #1").is_some());
    assert!(review_close_note(&open, "human", "closed #1 ok").is_none());
    assert!(review_close_note(&open, "w", "closed #2 ok").is_none());
    assert!(review_close_note(&open, "w", "closed #9 ok").is_none());
    assert!(review_close_note(&open, "w", "hello").is_none());
}

#[test]
fn the_human_admin_closes_an_ask_of_every_class_and_no_other_member_closes_a_plain_one() {
    // the human is the reserved name `admin`, which no member can take: its close counts for every class, the
    // one fold the board and the usage statistics share
    for text in [
        "seeking: help",
        "seeking: review: PR #7",
        "seeking: decision: A?",
    ] {
        let m = [
            msg(1, "asker", text, 5),
            msg(2, "admin", "closed #1 unresolved", 9),
        ];
        assert!(open_asks(&m, &[]).is_empty(), "{text}");
        assert!(close_counts("asker", text, "admin"), "{text}");
        assert_eq!(latest_close(&m, &m[0]), Some(CloseOutcome::Unresolved));
    }
    assert!(!close_counts("asker", "seeking: help", "other"));
}

#[test]
fn unknown_ask_note_names_a_word_whose_number_is_not_an_open_ask() {
    let ask = |seq| OpenAsk {
        seq,
        sender: "w".into(),
        text: "seeking: help".into(),
        ..OpenAsk::default()
    };
    let open = [ask(3)];
    for body in [
        "answer to #9: done",
        "closed #9",
        "closed #9 ok",
        "declined #9 cannot: no",
        "declined #9 busy: later",
        "failed #9: broke",
        "partial #9: half",
        "need-info #9: which?",
        "info #9: this one",
        "reopen #9: again",
        "moved #9: dm with bob",
    ] {
        let note = unknown_ask_note(&open, body).expect(body);
        assert!(note.contains("#9") && note.contains("ordinary"), "{note}");
        assert!(!note.contains(body), "{note}");
    }
    // an open ask, a plain message, a word with no number and the asker's own words stay silent
    for body in [
        "answer to #3: done",
        "closed #3",
        "need-info #3: which?",
        "hello",
        "answer to #x: done",
        "reopen #3: again",
        "moved #3: dm with bob",
        "reopen #x: again",
        "moved #9: not a dm",
        "seeking: help",
    ] {
        assert!(unknown_ask_note(&open, body).is_none(), "{body}");
    }
}

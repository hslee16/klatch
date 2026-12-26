//! The ask statistics and the board agree on what closes an ask (#2043): the fold counts a `review:` close only from
//! a member other than the asker and every other class only from the asker, and the report must say the same.

use super::stats_fixture::{NOW, exec, opts};
use super::*;
use crate::domain::StatsOptions;
use crate::store::AskStore;

const CLASSES: [&str; 5] = [
    "review: PR #7",
    "decision: which db",
    "overlap: src/a.rs",
    "interface: the api",
    "plain question",
];

/// One room with an ask by alice and a close by `closer`: whether the board still lists the ask, and the report's
/// number of closed asks.
fn board_and_report_after(class: &str, closer: &str, close: &str) -> (bool, i64) {
    let s = store();
    let rows = [
        (1, "alice", format!("seeking: {class}")),
        (2, closer, format!("closed #1{close}")),
    ];
    for (seq, sender, body) in rows {
        exec(
            &s,
            &format!(
                "INSERT INTO messages(room,seq,mid,sender,member,body,ts,attribution,label) \
                 VALUES('lobby',{seq},'m{seq}','{sender}','{sender}','{body}',{ts},'unattributed','public');",
                ts = NOW - 100 + seq
            ),
        );
    }
    let open = s.open_asks("lobby", NOW).unwrap().len();
    let report = s
        .usage_stats(&StatsOptions {
            room: Some("lobby".into()),
            ..opts()
        })
        .unwrap()
        .asks;
    assert_eq!(report.created, 1);
    (open == 1, report.closed)
}

#[test]
fn the_report_and_the_board_agree_on_who_may_close_an_ask_of_each_class() {
    for class in CLASSES {
        for closer in ["alice", "bob"] {
            for close in ["", " ok", " unresolved"] {
                let (still_open, closed) = board_and_report_after(class, closer, close);
                assert_eq!(
                    closed,
                    i64::from(!still_open),
                    "class {class:?}, closer {closer}, close {close:?}: board open {still_open}, report closed {closed}"
                );
            }
        }
    }
}

#[test]
fn a_review_ask_closed_by_its_asker_is_not_counted_closed_and_by_another_member_is() {
    assert_eq!(
        board_and_report_after("review: PR #7", "alice", " ok"),
        (true, 0)
    );
    assert_eq!(
        board_and_report_after("review: PR #7", "bob", " ok"),
        (false, 1)
    );
    assert_eq!(
        board_and_report_after("decision: x", "bob", " ok"),
        (true, 0)
    );
    assert_eq!(
        board_and_report_after("decision: x", "alice", " ok"),
        (false, 1)
    );
}

/// One room with an ask by alice followed by `thread` (sender, body) posts: whether the board lists the ask, and the
/// report's number of closed asks.
fn board_and_report_after_thread(class: &str, thread: &[(&str, &str)]) -> (bool, i64) {
    let s = store();
    let mut rows = vec![("alice", format!("seeking: {class}"))];
    rows.extend(thread.iter().map(|(who, body)| (*who, (*body).to_string())));
    for (i, (sender, body)) in rows.iter().enumerate() {
        let seq = i as i64 + 1;
        exec(
            &s,
            &format!(
                "INSERT INTO messages(room,seq,mid,sender,member,body,ts,attribution,label) \
                 VALUES('lobby',{seq},'m{seq}','{sender}','{sender}','{body}',{ts},'unattributed','public');",
                ts = NOW - 100 + seq
            ),
        );
    }
    let open = s.open_asks("lobby", NOW).unwrap().len();
    let report = s
        .usage_stats(&StatsOptions {
            room: Some("lobby".into()),
            ..opts()
        })
        .unwrap()
        .asks;
    assert_eq!(report.created, 1);
    (open == 1, report.closed)
}

#[test]
fn the_report_and_the_board_agree_after_a_reopen_for_every_class() {
    let threads: [&[(&str, &str)]; 8] = [
        &[("bob", "closed #1 ok"), ("alice", "reopen #1: not done")],
        &[("alice", "closed #1 ok"), ("alice", "reopen #1: not done")],
        &[("bob", "closed #1"), ("bob", "reopen #1: mine")],
        &[
            ("alice", "closed #1 ok"),
            ("alice", "reopen #1: again"),
            ("alice", "closed #1 ok"),
        ],
        &[
            ("bob", "closed #1 ok"),
            ("alice", "reopen #1: again"),
            ("bob", "closed #1 unresolved"),
        ],
        &[("alice", "reopen #1: never closed"), ("alice", "closed #1")],
        &[
            ("bob", "closed #1 ok"),
            ("alice", "reopen #2: other target"),
        ],
        &[("alice", "closed #1 ok"), ("alice", "reopen #1 no colon")],
    ];
    for class in CLASSES {
        for thread in threads {
            let (still_open, closed) = board_and_report_after_thread(class, thread);
            assert_eq!(
                closed,
                i64::from(!still_open),
                "class {class:?}, thread {thread:?}: board open {still_open}, report closed {closed}"
            );
        }
    }
}

#[test]
fn a_closed_then_reopened_ask_is_not_counted_closed() {
    assert_eq!(
        board_and_report_after_thread(
            "decision: x",
            &[("alice", "closed #1 ok"), ("alice", "reopen #1: more")]
        ),
        (true, 0)
    );
    assert_eq!(
        board_and_report_after_thread(
            "review: PR #7",
            &[
                ("bob", "closed #1 ok"),
                ("alice", "reopen #1: more"),
                ("bob", "closed #1 ok")
            ]
        ),
        (false, 1)
    );
}

#[test]
fn a_word_posted_before_the_ask_changes_neither_the_board_nor_the_report() {
    for (sender, early) in [
        ("alice", "closed #2 ok"),
        ("bob", "answer to #2: guessed"),
        ("alice", "reopen #2: early"),
    ] {
        let s = store();
        let rows = [(1, sender, early), (2, "alice", "seeking: decision: x")];
        for (seq, who, body) in rows {
            exec(
                &s,
                &format!(
                    "INSERT INTO messages(room,seq,mid,sender,member,body,ts,attribution,label) \
                     VALUES('lobby',{seq},'m{seq}','{who}','{who}','{body}',{ts},'unattributed','public');",
                    ts = NOW - 100 + seq
                ),
            );
        }
        assert_eq!(s.open_asks("lobby", NOW).unwrap().len(), 1, "{early}");
        let report = s
            .usage_stats(&StatsOptions {
                room: Some("lobby".into()),
                ..opts()
            })
            .unwrap()
            .asks;
        assert_eq!(
            (report.created, report.answered, report.closed),
            (1, 0, 0),
            "{early}"
        );
    }
}

#[test]
fn the_report_counts_goals_of_three_or_more_parts_and_the_pipelines_outside_sealed_labels() {
    let s = store();
    let rows = [
        (1, "goal: chain", "public"),
        (2, "part: #1 a", "public"),
        (3, "part: #1 after #2 b", "public"),
        (4, "part: #1 after #3 c", "public"),
        (5, "goal: sealed", "secret"),
        (6, "part: #5 a", "secret"),
        (7, "part: #5 after #6 b", "secret"),
        (8, "part: #5 after #7 c", "secret"),
    ];
    for (seq, body, label) in rows {
        exec(
            &s,
            &format!(
                "INSERT INTO messages(room,seq,mid,sender,member,body,ts,attribution,label) \
                 VALUES('lobby',{seq},'m{seq}','alice','alice','{body}',{ts},'unattributed','{label}');",
                ts = NOW - 100 + seq
            ),
        );
    }
    exec(
        &s,
        "INSERT INTO policy(key,value,ts) VALUES('sealed:secret','1',0);",
    );
    let goals = s.usage_stats(&opts()).unwrap().goals;
    assert_eq!((goals.counted, goals.pipeline), (1, 1));
}

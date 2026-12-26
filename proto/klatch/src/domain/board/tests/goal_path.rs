use super::*;
use crate::domain::{GoalTimes, PartTimes, critical_path, goal_times, render_path};

fn at(seq: i64, sender: &str, body: &str, ts: i64) -> Message {
    let mut m = msg(seq, (sender, body), ts);
    m.ts = ts;
    m
}

fn room() -> Vec<Message> {
    vec![
        at(1, "lead", "goal: ship it", 100),
        at(2, "lead", "part: #1 lexer", 101),
        at(3, "lead", "part: #1 after #2 grammar", 102),
        at(4, "lead", "part: #1 docs", 103),
        at(5, "a", "part-done: #2", 400),
        at(6, "b", "part-done: #4", 500),
        at(7, "c", "part-done: #3", 1000),
    ]
}

#[test]
fn the_timestamps_of_a_goal_are_read_from_its_posts() {
    let g = &goal_times(&room())[0];
    assert_eq!((g.seq, g.at), (1, 100));
    assert_eq!(
        g.parts,
        vec![
            PartTimes {
                seq: 2,
                after: None,
                posted: 101,
                done: Some((400, "a".into())),
                done_seq: 5
            },
            PartTimes {
                seq: 3,
                after: Some(2),
                posted: 102,
                done: Some((1000, "c".into())),
                done_seq: 7
            },
            PartTimes {
                seq: 4,
                after: None,
                posted: 103,
                done: Some((500, "b".into())),
                done_seq: 6
            },
        ]
    );
}

#[test]
fn the_critical_path_follows_the_part_that_ended_last_back_through_what_it_waited_on() {
    let r = critical_path(&goal_times(&room())[0]).unwrap();
    assert_eq!(r.elapsed, 900);
    let chain: Vec<_> = r
        .chain
        .iter()
        .map(|l| (l.part, l.member.as_str(), l.seconds))
        .collect();
    assert_eq!(chain, vec![(2, "a", 299), (3, "c", 600)]);
    assert_eq!(r.serial_tail, Some(500));
    assert_eq!(r.longest, (3, 600));
}

#[test]
fn the_report_names_parts_members_and_seconds_and_no_text() {
    let out = render_path(&critical_path(&goal_times(&room())[0]).unwrap());
    for want in [
        "goal #1",
        "900 s",
        "#2 by a (299 s)",
        "#3 by c (600 s)",
        "serial tail: 500 s",
        "longest part: #3, 67%",
    ] {
        assert!(out.contains(want), "{want}: {out}");
    }
    assert!(!out.contains("lexer") && !out.contains("ship it"), "{out}");
}

#[test]
fn a_goal_with_no_part_done_has_no_path_and_one_done_part_has_no_serial_tail() {
    let none = vec![at(1, "l", "goal: g", 10), at(2, "l", "part: #1 p", 11)];
    assert!(critical_path(&goal_times(&none)[0]).is_none());
    let one = vec![
        at(1, "l", "goal: g", 10),
        at(2, "l", "part: #1 p", 11),
        at(3, "a", "part-done: #2", 60),
    ];
    let r = critical_path(&goal_times(&one)[0]).unwrap();
    assert_eq!((r.elapsed, r.serial_tail, r.longest), (50, None, (2, 49)));
}

#[test]
fn a_part_of_a_goal_nobody_stated_and_a_second_done_for_the_same_part_are_ignored() {
    let m = vec![
        at(1, "l", "goal: g", 10),
        at(2, "l", "part: #1 p", 11),
        at(3, "l", "part: #9 stray", 12),
        at(4, "a", "part-done: #2", 60),
        at(5, "b", "part-done: #2", 90),
    ];
    let g = &goal_times(&m)[0];
    assert_eq!(g.parts.len(), 1);
    assert_eq!(g.parts[0].done, Some((60, "a".into())));
}

#[test]
fn a_goal_type_is_the_one_exported() {
    let _ = GoalTimes {
        seq: 1,
        at: 0,
        parts: Vec::new(),
    };
}

#[test]
fn idle_member_seconds_count_the_members_who_had_finished_while_a_part_was_open() {
    let r = critical_path(&goal_times(&room())[0]).unwrap();
    assert_eq!(r.idle, 600 + 500);
    let out = render_path(&r);
    assert!(out.contains("idle member-seconds: 1100"), "{out}");
}

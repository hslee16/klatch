use super::*;
use crate::domain::{Claim, Message};

fn claim(path: &str, owner: &str) -> Claim {
    Claim {
        path: path.into(),
        owner: owner.into(),
        reason: String::new(),
        expires: 10_000,
        scope: String::new(),
        since: 0,
    }
}

fn room() -> Vec<Message> {
    vec![
        msg(1, ("lead", "goal: ship the parser"), 100),
        msg(2, ("lead", "part: #1 write the lexer"), 101),
        msg(3, ("lead", "part: #1 after #2 write the grammar"), 102),
        msg(4, ("lead", "part: #1 write the docs"), 103),
    ]
}

#[test]
fn a_goal_with_three_parts_shows_each_part_and_what_waits_on_what() {
    let goals = goals::open_goals(&room(), &[]);
    assert_eq!(goals.len(), 1);
    let g = &goals[0];
    assert_eq!((g.seq, g.text.as_str()), (1, "ship the parser"));
    let states: Vec<_> = g.parts.iter().map(|p| (p.seq, p.state.clone())).collect();
    assert_eq!(
        states,
        vec![
            (2, goals::PartState::Open),
            (3, goals::PartState::Blocked(2)),
            (4, goals::PartState::Open)
        ]
    );
}

#[test]
fn a_claim_on_a_part_holds_it_and_a_done_part_unblocks_the_next() {
    let mut m = room();
    m.push(msg(5, ("dev", "part-done: #2"), 110));
    let held = [claim("part:4", "dev2")];
    let g = &goals::open_goals(&m, &held)[0];
    let states: Vec<_> = g.parts.iter().map(|p| p.state.clone()).collect();
    assert_eq!(
        states,
        vec![
            goals::PartState::Done,
            goals::PartState::Open,
            goals::PartState::Held("dev2".into())
        ]
    );
}

#[test]
fn a_goal_with_every_part_done_leaves_the_list_and_a_part_of_no_goal_is_ignored() {
    let mut m = room();
    for (i, p) in [2, 3, 4].iter().enumerate() {
        m.push(msg(
            10 + i as i64,
            ("dev", &format!("part-done: #{p}")),
            120,
        ));
    }
    assert!(goals::open_goals(&m, &[]).is_empty());
    let stray = vec![msg(1, ("x", "part: #99 nothing to attach to"), 5)];
    assert!(goals::open_goals(&stray, &[]).is_empty());
}

#[test]
fn the_bodies_are_built_in_one_form_and_refuse_empty_or_multiline_text() {
    assert_eq!(
        goals::goal_body(" ship it ").as_deref(),
        Ok("goal: ship it")
    );
    assert_eq!(
        goals::part_body(1, None, "lexer").as_deref(),
        Ok("part: #1 lexer")
    );
    assert_eq!(
        goals::part_body(1, Some(2), "grammar").as_deref(),
        Ok("part: #1 after #2 grammar")
    );
    assert_eq!(goals::part_done_body(4), "part-done: #4");
    assert!(goals::goal_body("").is_err());
    assert!(goals::part_body(1, None, "a\nb").is_err());
}

#[test]
fn the_section_names_each_part_with_its_state_and_escapes_the_text() {
    let mut m = room();
    m.push(msg(
        5,
        ("dev", "part: #1 hostile \u{202e}text\u{200b}"),
        104,
    ));
    let board = Board {
        room: "lobby".into(),
        goals: goals::open_goals(&m, &[claim("part:2", "dev")]),
        ..Default::default()
    };
    let out = render_board(&board, 200);
    assert!(out.contains("goals:\n"), "{out}");
    assert!(out.contains("#1 ship the parser"), "{out}");
    assert!(
        out.contains("part #2 held by dev: write the lexer"),
        "{out}"
    );
    assert!(
        out.contains("part #3 blocked by #2: write the grammar"),
        "{out}"
    );
    assert!(!out.contains(['\u{202e}', '\u{200b}']), "{out:?}");
}

#[test]
fn a_room_without_a_goal_prints_exactly_what_it_printed_before() {
    let out = render_board(
        &Board {
            room: "lobby".into(),
            ..Default::default()
        },
        200,
    );
    assert!(!out.contains("goals:"), "{out}");
}

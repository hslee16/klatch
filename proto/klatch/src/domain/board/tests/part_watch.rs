use crate::domain::{Goal, Part, PartState, PartStep, PartWatch};

fn goals(states: &[(i64, PartState)]) -> Vec<Goal> {
    vec![Goal {
        seq: 1,
        text: "g".into(),
        parts: states
            .iter()
            .map(|(seq, state)| Part {
                seq: *seq,
                text: "p".into(),
                after: None,
                state: state.clone(),
            })
            .collect(),
    }]
}

#[test]
fn a_part_that_is_done_at_the_first_look_ends_the_wait_at_once() {
    let mut w = PartWatch::default();
    assert_eq!(
        w.look(&goals(&[(2, PartState::Done), (3, PartState::Open)]), 2),
        PartStep::Done
    );
}

#[test]
fn a_part_nobody_has_held_keeps_the_wait_going_and_says_what_it_is() {
    let mut w = PartWatch::default();
    assert_eq!(
        w.look(&goals(&[(2, PartState::Open)]), 2),
        PartStep::Waiting(PartState::Open)
    );
    assert_eq!(
        w.look(&goals(&[(2, PartState::Open)]), 2),
        PartStep::Waiting(PartState::Open)
    );
}

#[test]
fn a_held_part_that_goes_free_without_being_done_is_reported_with_who_held_it() {
    let mut w = PartWatch::default();
    let held = goals(&[(2, PartState::Held("dev".into()))]);
    assert_eq!(
        w.look(&held, 2),
        PartStep::Waiting(PartState::Held("dev".into()))
    );
    assert_eq!(
        w.look(&goals(&[(2, PartState::Open)]), 2),
        PartStep::Freed("dev".into())
    );
}

#[test]
fn done_wins_over_freed_and_a_goal_that_finished_and_left_the_board_is_done() {
    let mut w = PartWatch::default();
    w.look(&goals(&[(2, PartState::Held("dev".into()))]), 2);
    assert_eq!(w.look(&goals(&[(2, PartState::Done)]), 2), PartStep::Done);
    let mut w = PartWatch::default();
    w.look(&goals(&[(2, PartState::Held("dev".into()))]), 2);
    assert_eq!(w.look(&[], 2), PartStep::Done);
}

#[test]
fn a_part_that_was_never_on_the_board_is_unknown() {
    let mut w = PartWatch::default();
    assert_eq!(
        w.look(&goals(&[(2, PartState::Open)]), 9),
        PartStep::Unknown
    );
    assert_eq!(w.look(&[], 9), PartStep::Unknown);
}

#[test]
fn a_blocked_part_is_reported_as_blocked_and_not_as_freed() {
    let mut w = PartWatch::default();
    assert_eq!(
        w.look(&goals(&[(3, PartState::Blocked(2))]), 3),
        PartStep::Waiting(PartState::Blocked(2))
    );
}

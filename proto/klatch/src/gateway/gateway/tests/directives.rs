//! `directive:` from a coordinating role (#3063): first in a capped view, with a count of explicit acknowledgements.

use super::*;
use crate::domain::{Importance, render_board};

fn lead() -> Principal {
    Principal::unattributed("lead")
}

/// A room with a coordinator `lead` and the members `alice`, `bob` and `carol`.
fn team() -> Gateway<SpyStore> {
    let g = open();
    g.admin_set_integrator(&admin(), "lead", true).unwrap();
    for who in [lead(), alice(), bob(), Principal::unattributed("carol")] {
        g.join(&who, "r").unwrap();
    }
    g
}

fn board_text(g: &Gateway<SpyStore>) -> String {
    render_board(&g.board(&alice(), "r").unwrap(), g.now())
}

fn class_of(g: &Gateway<SpyStore>, who: &Principal, seq: i64) -> Importance {
    let ranked = g.read_ranked(who, "r").unwrap();
    ranked.iter().find(|(_, m)| m.seq == seq).unwrap().0
}

#[test]
fn a_directive_of_a_coordinator_jumps_the_digest_queue() {
    let g = team();
    g.post(&bob(), "r", "an ordinary line").unwrap(); // 1
    g.post(&lead(), "r", "directive: stop pushing to main")
        .unwrap(); // 2
    assert_eq!(class_of(&g, &alice(), 2), Importance::Ask);
    assert_eq!(g.read_ranked(&alice(), "r").unwrap()[0].1.seq, 2);
}

#[test]
fn the_count_is_of_explicit_answers_with_one_member_offline() {
    let g = team();
    g.post(&lead(), "r", "directive: stop pushing to main")
        .unwrap(); // 1
    assert!(
        board_text(&g).contains("0 of 3 acknowledged"),
        "{}",
        board_text(&g)
    );
    g.post(&alice(), "r", "declined #1 busy: in a build")
        .unwrap();
    // the latest answer of a member is the one counted, once
    g.post(&alice(), "r", "ack #1").unwrap();
    g.post(&lead(), "r", "ack #1").unwrap();
    g.post(&bob(), "r", "declined #1 cannot: no access")
        .unwrap();
    g.post(&bob(), "r", "ack #12").unwrap();
    // carol is offline: reading is not acknowledging
    let text = board_text(&g);
    assert!(text.contains("#1 lead"), "{text}");
    assert!(text.contains("1 of 3 acknowledged, 1 declined"), "{text}");
}

#[test]
fn a_directive_of_an_ordinary_member_is_an_ordinary_message() {
    let g = team();
    g.post(&bob(), "r", "directive: stop everything").unwrap(); // 1
    g.post(&alice(), "r", "ack #1").unwrap();
    assert!(
        !board_text(&g).contains("acknowledged"),
        "{}",
        board_text(&g)
    );
    assert_eq!(
        class_of(&g, &Principal::unattributed("carol"), 1),
        Importance::Rest
    );
}

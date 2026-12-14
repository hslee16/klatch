//! `who` and the board show the seat a member name is (#2771): its kind and who holds it.
use super::*;
use crate::domain::SeatShown;

fn shown(holder: &str, live: bool) -> Option<SeatShown> {
    Some(SeatShown {
        kind: "persistent".into(),
        holder: holder.into(),
        live,
    })
}

fn who_of(seat: Option<SeatShown>) -> String {
    let mut m = peer("landing", 990, None);
    m.seat = seat;
    render_who(&[m], 1000, false)
}

fn board_of(seat: Option<SeatShown>) -> String {
    let board = Board {
        room: "lobby".into(),
        members: vec![BoardMember {
            status_ts: 0,
            name: "landing".into(),
            last_seen: 990,
            status: None,
            parent: None,
            parked: None,
            kind: None,
            place: None,
            advisory: false,
            evidence: Default::default(),
            harness_shown: None,
            declared_harness: None,
            seat,
        }],
        ..Default::default()
    };
    render_board(&board, 1000)
}

#[test]
fn who_says_a_persistent_seat_and_the_session_that_holds_it() {
    let who = who_of(shown("bb9dd9ab-1111-2222", true));
    assert!(
        who.contains("\tseat: persistent, held by session bb9dd9ab\t"),
        "{who}"
    );
}

#[test]
fn who_says_when_a_seat_is_unheld_or_its_holder_is_silent() {
    let who = who_of(shown("", false));
    assert!(who.contains("\tseat: persistent, unheld\t"), "{who}");
    let who = who_of(shown("bb9dd9ab-1111", false));
    assert!(
        who.contains("\tseat: persistent, last held by session bb9dd9ab (not heard from lately)\t"),
        "{who}"
    );
}

#[test]
fn a_name_with_no_seat_is_ephemeral_and_shows_no_seat_text() {
    assert!(!who_of(None).contains("seat"));
    assert!(!board_of(None).contains("seat"));
}

#[test]
fn the_board_member_line_carries_the_seat_too() {
    let out = board_of(shown("bb9dd9ab-1111", true));
    assert!(
        out.contains(", seat: persistent, held by session bb9dd9ab,"),
        "{out}"
    );
}

#[test]
fn a_hostile_holder_text_is_flattened_and_bounded() {
    let evil = format!("x\u{1b}[31m\r\n\ttab{}", "y".repeat(500));
    let who = who_of(shown(&evil, true));
    assert_eq!(who.lines().count(), 1, "{who:?}");
    assert!(!who.contains('\u{1b}') && !who.contains('\r'));
    assert!(who.len() < 500, "{}", who.len());
}

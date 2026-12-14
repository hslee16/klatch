//! `who` and the board show the seat a member name is, read from the seats table (#2771): display only.

use super::*;
use crate::domain::{ClaimMode, SeatClaim, SeatShown};
use crate::store::MemberStore;

fn claim<'a>(name: &'a str, session: &'a str) -> SeatClaim<'a> {
    SeatClaim {
        name,
        session,
        mode: ClaimMode::Implicit,
        proves_credential: false,
        was_here: false,
    }
}

fn who_seat(g: &Gateway<SpyStore>, name: &str) -> Option<SeatShown> {
    g.who(&alice(), "lobby")
        .unwrap()
        .into_iter()
        .find(|m| m.name == name)
        .unwrap()
        .seat
}

fn board_seat(g: &Gateway<SpyStore>, name: &str) -> Option<SeatShown> {
    g.board(&alice(), "lobby")
        .unwrap()
        .members
        .into_iter()
        .find(|m| m.name == name)
        .unwrap()
        .seat
}

fn lobby() -> (Gateway<SpyStore>, Rc<std::cell::Cell<i64>>) {
    let (g, t) = timed();
    g.join(&alice(), "lobby").unwrap();
    g.join(&bob(), "lobby").unwrap();
    (g, t)
}

#[test]
fn a_member_with_a_seat_shows_its_kind_and_live_holder_and_one_without_shows_none() {
    let (g, _) = lobby();
    g.store
        .claim_seat(&claim("alice", "sess-1"), 1_000)
        .unwrap();
    let want = Some(SeatShown {
        kind: "persistent".into(),
        holder: "sess-1".into(),
        live: true,
    });
    assert_eq!(who_seat(&g, "alice"), want);
    assert_eq!(board_seat(&g, "alice"), want);
    assert_eq!(who_seat(&g, "bob"), None);
    assert_eq!(board_seat(&g, "bob"), None);
}

#[test]
fn a_holder_not_heard_from_within_the_lease_is_shown_not_live_and_a_released_seat_unheld() {
    let (g, t) = lobby();
    g.store
        .claim_seat(&claim("alice", "sess-1"), 1_000)
        .unwrap();
    t.set(1_000 + crate::domain::SEAT_LEASE_SECS + 5);
    let s = who_seat(&g, "alice").unwrap();
    assert_eq!((s.holder.as_str(), s.live), ("sess-1", false));
    g.store.release_seat("alice", "sess-1", t.get()).unwrap();
    let s = who_seat(&g, "alice").unwrap();
    assert_eq!((s.holder.as_str(), s.live), ("", false));
}

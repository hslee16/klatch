//! A direct message seats its recipient and is not the recipient's presence (#2326): only what a member runs moves
//! its last-seen time.

use super::*;
use crate::domain::{MemberInfo, render_receipts, render_who};
use std::cell::Cell;
use std::rc::Rc;

const ROOM: &str = "dm.alice.bob";
const DAY: i64 = 86_400;

fn member(g: &Gateway<SpyStore>, name: &str) -> MemberInfo {
    let all = g.who(&alice(), ROOM).unwrap();
    all.into_iter().find(|m| m.name == name).expect("a seat")
}

fn who_text(g: &Gateway<SpyStore>, t: &Rc<Cell<i64>>) -> String {
    render_who(&g.who(&alice(), ROOM).unwrap(), t.get(), true)
}

fn receipt_text(g: &Gateway<SpyStore>, t: &Rc<Cell<i64>>, seq: i64) -> String {
    render_receipts(&g.receipt(&alice(), ROOM, seq).unwrap(), t.get())
}

#[test]
fn a_later_dm_does_not_move_the_last_seen_of_a_recipient_that_ran_nothing() {
    let (g, t) = timed();
    g.dm(&alice(), "bob", "first", None).unwrap();
    g.read(&bob(), ROOM, true).unwrap();
    let seen = member(&g, "bob").last_seen;
    t.set(t.get() + 9_000);
    let (_, posted) = g.dm(&alice(), "bob", "second", None).unwrap();
    assert_eq!(member(&g, "bob").last_seen, seen);
    let receipt = receipt_text(&g, &t, posted.seq);
    assert!(
        receipt.contains("bob: not seen since the post (last seen 2h"),
        "{receipt}"
    );
}

#[test]
fn a_recipient_seated_by_a_dm_reads_never_seen_until_it_runs_something() {
    let (g, t) = timed();
    let (_, posted) = g.dm(&alice(), "bob", "first", None).unwrap();
    t.set(t.get() + 9_000);
    g.dm(&alice(), "bob", "second", None).unwrap();
    let who = who_text(&g, &t);
    assert!(who.contains("bob\tnever seen in this room"), "{who}");
    let receipt = receipt_text(&g, &t, posted.seq);
    assert!(
        receipt.contains("bob: not seen since the post (never seen in this room)"),
        "{receipt}"
    );
    g.read(&bob(), ROOM, true).unwrap();
    assert_eq!(member(&g, "bob").last_seen, t.get());
}

/// A clock that moves a second each time it is asked.
struct Ticking(Cell<i64>);

impl Clock for Ticking {
    fn now(&self) -> i64 {
        self.0.set(self.0.get() + 1);
        self.0.get()
    }
}

#[test]
fn a_recipient_is_seated_no_later_than_the_first_message_so_its_receipt_lists_it() {
    let g = Gateway::new(SpyStore::new(), Ticking(Cell::new(1_000)), AllowAll);
    let (_, posted) = g.dm(&alice(), "bob", "first", None).unwrap();
    let rows = g.receipt(&alice(), ROOM, posted.seq).unwrap().rows;
    assert_eq!(rows.len(), 1, "{rows:?}");
}

#[test]
fn housekeeping_keeps_a_new_seat_so_the_digest_still_shows_the_dm() {
    let (g, t) = timed();
    t.set(10 * DAY);
    g.dm(&alice(), "bob", "first", None).unwrap();
    t.set(t.get() + 60);
    g.prune_members(&alice(), DAY).unwrap();
    let digest = g.digest(&bob()).unwrap();
    assert_eq!(digest.rooms[0].room, ROOM);
}

#[test]
fn housekeeping_keeps_the_seat_of_an_absent_recipient_with_recent_unread_mail() {
    let (g, t) = timed();
    g.dm(&alice(), "bob", "first", None).unwrap();
    g.read(&bob(), ROOM, true).unwrap();
    t.set(t.get() + 10 * DAY);
    g.dm(&alice(), "bob", "second", None).unwrap();
    g.prune_members(&alice(), DAY).unwrap();
    assert_eq!(g.who(&alice(), ROOM).unwrap().len(), 2);
}

#[test]
fn housekeeping_drops_an_old_seat_once_its_mail_is_older_than_the_retention_or_read() {
    let (g, t) = timed();
    g.dm(&alice(), "bob", "never read", None).unwrap();
    g.join(&alice(), "other").unwrap();
    t.set(t.get() + 10 * DAY);
    g.read(&alice(), ROOM, true).unwrap();
    g.prune_members(&alice(), DAY).unwrap();
    let names: Vec<String> = g
        .who(&alice(), ROOM)
        .unwrap()
        .into_iter()
        .map(|m| m.name)
        .collect();
    assert_eq!(names, ["alice"]);
}

#[test]
fn an_ordinary_room_keeps_no_seat_for_unread_messages() {
    let (g, t) = timed();
    g.join(&bob(), "r").unwrap();
    t.set(t.get() + 10 * DAY);
    g.post(&alice(), "r", "news").unwrap();
    g.prune_members(&alice(), DAY).unwrap();
    assert_eq!(g.who(&alice(), "r").unwrap().len(), 1);
}

#[test]
fn a_parked_recipient_that_never_ran_here_is_not_given_an_age_on_the_board() {
    let (g, t) = timed();
    t.set(10 * DAY);
    g.join(&bob(), "r").unwrap();
    g.post(&bob(), "r", "parked: build, back by 2h").unwrap();
    g.dm(&alice(), "bob", "first", None).unwrap();
    let board = g.board(&alice(), ROOM).unwrap();
    let text = crate::domain::render_board(&board, t.get());
    assert!(text.contains("bob never seen in this room"), "{text}");
}

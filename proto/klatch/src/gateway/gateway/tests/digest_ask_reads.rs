//! A digest of a room reads the room's open asks once (#2562): each read tests the body prefix of every message of the
//! room, and the steps of a digest (sweep, addressing, ranking, reports, notes, backlog) used to make one each.

use super::*;

fn reads(g: &Gateway<SpyStore>) -> usize {
    g.store.open_ask_reads.get()
}

fn busy_room() -> Gateway<SpyStore> {
    let g = open();
    for m in ["alice", "bob", "carol"] {
        g.join(&Principal::unattributed(m), "r").unwrap();
    }
    g.post(&alice(), "r", "seeking: a retry limit").unwrap();
    g.post(&alice(), "r", "chatter").unwrap();
    g
}

#[test]
fn a_digest_with_unread_asks_and_routing_reads_the_open_asks_once() {
    let g = busy_room();
    let carol = Principal::unattributed("carol");
    let before = reads(&g);
    let d = g.digest(&carol).unwrap();
    assert_eq!(reads(&g) - before, 1, "one read of the room's asks");
    assert_eq!(d.rooms[0].messages.len(), 2, "what it says is unchanged");
}

#[test]
fn a_session_start_digest_with_its_backlog_reads_them_once_and_still_lists_the_backlog() {
    let g = busy_room();
    let bob = bob();
    let before = reads(&g);
    let d = g.digest_with(&bob, true).unwrap();
    assert_eq!(reads(&g) - before, 1);
    assert_eq!(d.rooms[0].backlog.len(), 1, "{:?}", d.rooms[0].backlog);
}

#[test]
fn an_idle_digest_reads_them_once_per_room() {
    let g = busy_room();
    g.join(&alice(), "s").unwrap();
    let before = reads(&g);
    g.digest(&alice()).unwrap();
    assert_eq!(reads(&g) - before, 2, "two rooms, one read each");
}

#[test]
fn a_muted_member_is_still_shown_the_ask_routed_to_it() {
    let g = busy_room();
    let carol = Principal::unattributed("carol");
    g.set_muted(&carol, "r", true).unwrap();
    let before = reads(&g);
    let d = g.digest(&carol).unwrap();
    assert_eq!(reads(&g) - before, 1);
    assert!(
        d.rooms[0].messages.iter().all(|m| m.body != "chatter"),
        "muted chatter stays held back"
    );
}

#[test]
fn a_narrowed_view_shares_the_digests_read_of_the_asks_and_hides_the_same_messages() {
    let g = busy_room();
    let carol = Principal::unattributed("carol");
    g.set_scope(&alice(), "git:a").unwrap();
    g.set_scope(&carol, "git:c").unwrap();
    g.set_delivery_view(&carol, DeliveryView::Scope).unwrap();
    let before = reads(&g);
    let d = g.digest(&carol).unwrap();
    assert_eq!(reads(&g) - before, 1, "the view checks reuse the one read");
    let bodies: Vec<&str> = d.rooms[0]
        .messages
        .iter()
        .map(|m| m.body.as_str())
        .collect();
    assert_eq!(
        bodies,
        ["seeking: a retry limit"],
        "only the routed ask passes"
    );
    assert_eq!(d.rooms[0].outside_view.map(|(n, _)| n), Some(1));
}

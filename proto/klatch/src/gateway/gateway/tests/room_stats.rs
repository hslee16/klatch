//! #3058, tier 2: a member of a room reads that room's counts. A member can already read every message of the room, so
//! the rule is membership; a non-member learns nothing, a direct message room is never in a third member's output, and
//! no message text reaches the numbers.

use super::*;

fn carol() -> Principal {
    Principal::unattributed("carol")
}

fn busy_lobby() -> Gateway<SpyStore> {
    let (g, _) = timed();
    g.join(&alice(), "lobby").unwrap();
    g.join(&bob(), "lobby").unwrap();
    g.post(&alice(), "lobby", "first from alice").unwrap();
    g.post(&alice(), "lobby", "second from alice").unwrap();
    g.post(&bob(), "lobby", "one from bob").unwrap();
    g.post(&alice(), "lobby", "seeking: a slugify helper")
        .unwrap();
    g
}

#[test]
fn a_member_reads_the_counts_of_its_room() {
    let g = busy_lobby();
    let s = g.room_stats(&bob(), "lobby").unwrap();
    assert_eq!(s.room, "lobby");
    assert_eq!(s.messages, 4);
    assert_eq!(s.senders, 2);
    assert_eq!(
        s.senders_top,
        vec![("alice".to_string(), 3), ("bob".to_string(), 1)]
    );
    assert_eq!(s.asks_created, 1);
    assert_eq!(s.asks_answered, 0);
}

#[test]
fn a_member_who_never_posted_is_counted_as_silent() {
    let g = busy_lobby();
    g.join(&carol(), "lobby").unwrap();
    let s = g.room_stats(&alice(), "lobby").unwrap();
    assert_eq!(s.members, 3);
    assert_eq!(s.never_posted, 1);
}

#[test]
fn a_non_member_is_refused_and_the_refusal_names_nothing() {
    let g = busy_lobby();
    let err = format!("{:?}", g.room_stats(&carol(), "lobby").unwrap_err());
    for leak in ["alice", "bob", "first from alice", "4"] {
        assert!(!err.contains(leak), "the refusal leaked {leak:?}: {err}");
    }
    assert!(is_refused(g.room_stats(&carol(), "lobby")));
}

#[test]
fn a_member_asking_about_another_room_is_refused() {
    let g = busy_lobby();
    g.join(&carol(), "other").unwrap();
    assert!(is_refused(g.room_stats(&carol(), "lobby")));
    assert!(g.room_stats(&carol(), "other").is_ok());
}

#[test]
fn a_direct_message_room_is_never_readable_by_a_third_member() {
    let (g, _) = timed();
    g.join(&carol(), "lobby").unwrap();
    let (room, _) = g.dm(&alice(), "bob", "private words", None).unwrap();
    assert!(g.room_stats(&alice(), &room).is_ok());
    assert!(g.room_stats(&bob(), &room).is_ok());
    assert!(is_refused(g.room_stats(&carol(), &room)));
}

#[test]
fn the_numbers_carry_no_message_text() {
    let (g, _) = timed();
    g.join(&alice(), "lobby").unwrap();
    g.post(&alice(), "lobby", "MARKER-3058-body").unwrap();
    g.post(&alice(), "lobby", "seeking: MARKER-3058-ask")
        .unwrap();
    g.claim(
        &alice(),
        "lobby",
        &ClaimSpec::new("src/lib.rs", 600, "MARKER-3058-note"),
    )
    .unwrap();
    let s = g.room_stats(&alice(), "lobby").unwrap();
    let all = format!("{:?}\n{}\n{}", s, s.to_text(), s.to_json());
    assert!(
        !all.contains("MARKER-3058"),
        "text reached the counts: {all}"
    );
}

#[test]
fn it_reads_without_moving_the_cursor() {
    let g = busy_lobby();
    let before = g.read(&bob(), "lobby", false).unwrap().len();
    g.room_stats(&bob(), "lobby").unwrap();
    assert_eq!(g.read(&bob(), "lobby", false).unwrap().len(), before);
}

#[test]
fn asks_reopened_and_closed_unresolved_are_counted() {
    let (g, _) = timed();
    g.join(&alice(), "lobby").unwrap();
    g.join(&bob(), "lobby").unwrap();
    let first = g.post(&alice(), "lobby", "seeking: a port").unwrap().seq;
    g.post(&bob(), "lobby", &format!("answer to #{first}: 80"))
        .unwrap();
    g.post(&alice(), "lobby", &format!("closed #{first} ok"))
        .unwrap();
    g.post(&alice(), "lobby", &format!("reopen #{first}: wrong port"))
        .unwrap();
    g.post(&alice(), "lobby", &format!("closed #{first} unresolved"))
        .unwrap();
    let second = g.post(&alice(), "lobby", "seeking: a host").unwrap().seq;
    g.post(&alice(), "lobby", &format!("closed #{second} ok"))
        .unwrap();
    // another member's reopen does not count, as on the board
    g.post(&bob(), "lobby", &format!("reopen #{second}: no"))
        .unwrap();
    let s = g.room_stats(&bob(), "lobby").unwrap();
    assert_eq!(
        (s.asks_closed, s.asks_reopened, s.asks_unresolved),
        (2, 1, 1)
    );
}

#[test]
fn status_lines_are_counted_apart_from_the_rest() {
    let (g, _) = timed();
    g.join(&alice(), "lobby").unwrap();
    for body in [
        "status: done",
        "working: the parser",
        "parked: a build, back soon",
        "pr: #4 a title",
        "merged: #4",
        "handoff: it to bob",
        "the status: of this is prose",
        "Status report follows",
    ] {
        g.post(&alice(), "lobby", body).unwrap();
    }
    let s = g.room_stats(&alice(), "lobby").unwrap();
    assert_eq!((s.status_messages, s.messages), (5, 8));
    assert!(
        s.to_text().contains("status lines: 5 of 8"),
        "{}",
        s.to_text()
    );
}

#[test]
fn a_lease_that_ran_out_while_held_is_counted() {
    let (g, t) = timed();
    g.join(&alice(), "lobby").unwrap();
    g.join(&bob(), "lobby").unwrap();
    let spec = ClaimSpec::new("src/lib.rs", 60, "");
    g.claim(&alice(), "lobby", &spec).unwrap();
    assert_eq!(g.room_stats(&bob(), "lobby").unwrap().leases_expired, 0);
    t.set(t.get() + 3600);
    g.claim(&bob(), "lobby", &spec).unwrap();
    let s = g.room_stats(&bob(), "lobby").unwrap();
    assert_eq!(s.leases_expired, 1);
    assert!(s.hold_median.is_some(), "{s:?}");
}

fn claimed(paths: &[&str]) -> (Gateway<SpyStore>, std::rc::Rc<std::cell::Cell<i64>>) {
    let (g, t) = timed();
    g.join(&alice(), "lobby").unwrap();
    for path in paths {
        g.claim(&alice(), "lobby", &ClaimSpec::new(path, 1_000, ""))
            .unwrap();
    }
    (g, t)
}

/// #3257: how many claims reached a `finished:` line of their holder, and the median seconds from the claim to it.
fn finishes(g: &Gateway<SpyStore>) -> (i64, Option<i64>) {
    let s = g.room_stats(&alice(), "lobby").unwrap();
    (s.finishes, s.finish_median)
}

#[test]
fn a_finished_line_of_the_holder_times_its_claim_once() {
    let (g, t) = claimed(&["ticket:12"]);
    assert_eq!(finishes(&g), (0, None));
    t.set(1_090);
    g.post(&alice(), "lobby", "finished: the thing").unwrap();
    t.set(1_500);
    g.post(&alice(), "lobby", "finished: the thing again")
        .unwrap();
    assert_eq!(finishes(&g), (1, Some(90)));
}

#[test]
fn a_numbered_finished_line_counts_too() {
    let (g, t) = claimed(&["ticket:12"]);
    t.set(1_030);
    g.post(&alice(), "lobby", "finished #7").unwrap();
    assert_eq!(finishes(&g), (1, Some(30)));
}

#[test]
fn a_finished_line_picks_the_only_ticket_claim_among_several() {
    let (g, t) = claimed(&["src/a.rs", "ticket:12"]);
    t.set(1_060);
    g.post(&alice(), "lobby", "finished: the thing").unwrap();
    assert_eq!(finishes(&g), (1, Some(60)));
}

#[test]
fn a_finished_line_that_could_mean_two_claims_times_neither() {
    let (g, t) = claimed(&["ticket:12", "ticket:13"]);
    t.set(1_060);
    g.post(&alice(), "lobby", "finished: the thing").unwrap();
    assert_eq!(finishes(&g), (0, None));
}

#[test]
fn another_members_finished_line_or_other_text_times_nothing() {
    let (g, t) = claimed(&["ticket:12"]);
    g.join(&bob(), "lobby").unwrap();
    t.set(1_060);
    g.post(&bob(), "lobby", "finished: the thing").unwrap();
    g.post(&alice(), "lobby", "not finished: the thing")
        .unwrap();
    g.post(&alice(), "lobby", "finishedness: high").unwrap();
    assert_eq!(finishes(&g), (0, None));
}

/// alice mentions bob (who later posts) and carol (who never does), asks once, and bob answers it.
fn talking_lobby() -> Gateway<SpyStore> {
    let (g, _) = timed();
    for who in [alice(), bob(), carol()] {
        g.join(&who, "lobby").unwrap();
    }
    g.post(&alice(), "lobby", "@bob @carol MARKER-3058-mention")
        .unwrap();
    let ask = g.post(&alice(), "lobby", "seeking: a port").unwrap().seq;
    g.post(&bob(), "lobby", &format!("answer to #{ask}: 80"))
        .unwrap();
    g
}

#[test]
fn each_member_has_the_asks_it_opened_and_the_answers_it_gave() {
    let s = talking_lobby().room_stats(&bob(), "lobby").unwrap();
    assert_eq!(s.asks_opened_by, vec![("alice".to_string(), 1)]);
    assert_eq!(s.answers_given_by, vec![("bob".to_string(), 1)]);
}

#[test]
fn a_mention_counts_as_replied_when_the_member_named_posts_later() {
    let g = talking_lobby();
    let s = g.room_stats(&alice(), "lobby").unwrap();
    assert_eq!((s.mentions, s.mentions_replied), (2, 1));
    let all = format!("{:?}\n{}\n{}", s, s.to_text(), s.to_json());
    assert!(!all.contains("MARKER-3058"), "{all}");
}

#[test]
fn a_member_who_posted_and_never_read_is_counted() {
    let g = talking_lobby();
    assert_eq!(g.room_stats(&alice(), "lobby").unwrap().never_read, 2);
    g.read(&bob(), "lobby", true).unwrap();
    assert_eq!(g.room_stats(&alice(), "lobby").unwrap().never_read, 1);
}

/// The gateway routes an ask to members of the room by itself. A routed ask counts as answered only when the member it
/// went to answers it, so another member's answer does not count for the rest.
#[test]
fn routed_asks_are_counted_with_the_answers_of_the_member_routed_to() {
    let g = talking_lobby();
    let s = g.room_stats(&bob(), "lobby").unwrap();
    // alice's ask went to bob and carol; bob answered it
    assert_eq!((s.routed, s.routed_answered), (2, 1));
    let second = g.post(&alice(), "lobby", "seeking: a host").unwrap().seq;
    g.post(&carol(), "lobby", &format!("answer to #{second}: here"))
        .unwrap();
    let s = g.room_stats(&bob(), "lobby").unwrap();
    assert_eq!((s.routed, s.routed_answered), (4, 2));
    assert!(
        s.to_text()
            .contains("asks routed to a member: 4, answered by that member: 2"),
        "{}",
        s.to_text()
    );
    #[cfg(feature = "client")]
    assert_eq!(s.to_json()["routed"]["answered"], 2);
}

#[test]
fn a_room_with_no_routed_ask_says_nothing_about_routing() {
    let (g, _) = timed();
    g.join(&alice(), "lobby").unwrap();
    g.post(&alice(), "lobby", "seeking: a port").unwrap();
    let s = g.room_stats(&alice(), "lobby").unwrap();
    assert_eq!((s.routed, s.routed_answered), (0, 0));
    assert!(!s.to_text().contains("routed"), "{}", s.to_text());
}

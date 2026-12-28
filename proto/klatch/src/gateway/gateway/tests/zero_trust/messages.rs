//! Zero trust classification, area: messages, reading and the room board.
//! How to add a method is in the comment of `zero_trust.rs`.

use super::*;

#[rustfmt::skip]
pub(super) const GUARDED: &[(&str, Call)] = &[
    ("join", |g, w| refused(g.join(w, "r"))),
    ("join_with_harness", |g, w| refused(g.join_with_harness(w, "r", &crate::harness::Generic))),
    ("post", |g, w| refused(g.post(w, "r", "x"))),
    ("post_labeled", |g, w| refused(g.post_labeled(w, ("r", "x", None)))),
    ("post_handoff", |g, w| refused(g.post_handoff(w, ("r", "x", None), &crate::gateway::Handoff {kind: "k", payload: None}))),
    ("post_scoped", |g, w| refused(g.post_scoped(w, ("r", "seeking: x", None), "git:foo"))),
    ("post_ask", |g, w| refused(g.post_ask(w, ("r", "seeking: x", None), None, &[]))),
    ("dm", |g, w| refused(g.dm(w, "bob", "x", None))),
    ("read", |g, w| refused(g.read(w, "r", true))),
    ("read_through", |g, w| refused(g.read_through(w, "r", 1))),
    ("read_ranked", |g, w| refused(g.read_ranked(w, "r"))),
    ("rank", |g, w| refused(g.rank(w, "r", Vec::new()))),
    ("mark_shown", |g, w| refused(g.mark_shown(w, "r", crate::store::Shown::Read, &[1]))),
    ("tail", |g, w| refused(g.tail(w, "r", (0, 10)))),
    ("admin_tail_scan", |g, w| refused(g.admin_tail_scan(w, "r", (0, 10)))),
    ("history", |g, w| refused(g.history(w, "r", crate::gateway::HistoryRange::default()))),
    ("find_answered_in", |g, w| refused(g.find_answered_in(w, "r", "port"))),
    ("head", |g, w| refused(g.head(w, "r"))),
    ("ack", |g, w| refused(g.ack(w, "r", 1))),
    ("first_post_unread", |g, w| refused(g.first_post_unread(w, "r"))),
    ("who", |g, w| refused(g.who(w, "r"))),
    ("receipt", |g, w| refused(g.receipt(w, "r", 1))),
    ("board", |g, w| refused(g.board(w, "r"))),
    ("open_asks", |g, w| refused(g.open_asks(w, "r"))),
    ("open_questions", |g, w| refused(g.open_questions(w, "r", false))),
    ("stuck", |g, w| refused(g.stuck(w, "r"))),
    ("ask_routes", |g, w| refused(g.ask_routes(w, "r"))),
    ("member_card", |g, w| refused(g.member_card(w, "r", "bob"))),
    ("room_stats", |g, w| refused(g.room_stats(w, "r"))),
    // another member's data
    ("hook_runs", |g, w| refused(g.hook_runs(w, "bob"))),
];

#[rustfmt::skip]
pub(super) const OWN_RECORD: &[(&str, &str)] = &[
    ("record_user_decision", "reads and posts only in the caller's own rooms, under the guards of a post (#3253)"),
    ("new", "builds the gateway"),
    ("with_notifier", "builds the gateway: who is told of a stored post"),
    ("for_members", "builds the gateway: members' admin acts need the admin agent role"),
    ("now", "the clock"),
    ("digest", "asks the guard once per room and reports the rooms it refused"),
    ("digest_with", "the same, with the backlog"),
    ("with_leases", "builds the gateway: where liveness comes from"),
    ("with_harness_records", "builds the gateway: where the display-only harness of a member is read from"),
];

#[rustfmt::skip]
pub(super) const NO_PRINCIPAL: &[&str] = &[
    "new",
    "with_notifier",
    "for_members",
    "now",
    "with_leases",
    "with_harness_records",
    // asks the guard once per room, so a principal whose credential ended is refused for every room (#161)
    "digest",
    "digest_with",
];

#[rustfmt::skip]
pub(super) const AFTER_END: &[(&str, OwnCall, Option<&str>)] = &[
    ("record_user_decision", |g, w| g.record_user_decision(w, 1, "yes").map(|_| ()), None),
];

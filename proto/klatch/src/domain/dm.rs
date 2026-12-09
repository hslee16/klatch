//! Direct messages are two-member rooms (DESIGN D3, ticket #43). Their name is made from the two members, in
//! sorted order, so either side finds the same room.

use crate::domain::valid_name;

/// The prefix of every direct-message room. A room with this prefix that was not made by `dm` is refused.
pub const DM_PREFIX: &str = "dm.";

/// How many messages in a row between the same two members in a shared room make the digest suggest a dm (#1190).
pub const DM_NUDGE_MESSAGES: usize = 4;

/// The run lengths at which the digest, `wait` and `read` show the nudge: first at 4, and once more at 6 for a pair
/// that is still exchanging with no dm yet (#1222).
pub const DM_NUDGE_THRESHOLDS: [usize; 2] = [DM_NUDGE_MESSAGES, 6];

/// How many of a room's newest messages the nudge looks at: a bounded read, never the room's whole history.
pub const DM_NUDGE_WINDOW: usize = 64;

/// The newest run of messages sent by only two members, from the senders of a room's newest messages in order: the
/// two names (the last sender first) and the length of the run. `None` when one member sent them all or there are none.
/// Pure, so the digest nudge (#1190) and the mediator proposal (#1191) count an exchange the same way.
pub fn exchange_run<'a>(senders: &[&'a str]) -> Option<(&'a str, &'a str, usize)> {
    let last = *senders.last()?;
    let other = *senders.iter().rev().find(|s| **s != last)?;
    let len = senders
        .iter()
        .rev()
        .take_while(|s| **s == last || **s == other)
        .count();
    Some((last, other, len))
}

/// The long exchange `me` is shown the Nth message of (#1190, #1209): from a room's newest messages as `(seq, sender)`
/// pairs in order, and the `seq`s handed to `me` just now, the peer and the length of the newest run of messages sent
/// by only two members, when `me` is one of them, the run is at least `DM_NUDGE_MESSAGES` long, the peer's name is
/// valid, and `shown` carries the first message of the peer at or past the Nth place of the run (the one that crosses
/// the threshold for `me`, since its own messages are never shown to it). That message is handed over once, so the
/// answer is given once, whichever of the digest, `wait` or `read` hands it over. Pure: whether the room has three
/// members and whether the two have a dm are the caller's to check.
pub fn crossing_exchange(me: &str, rows: &[(i64, &str)], shown: &[i64]) -> Option<(String, usize)> {
    let senders: Vec<&str> = rows.iter().map(|r| r.1).collect();
    let (last, other, len) = exchange_run(&senders)?;
    let peer = exchange_peer(me, last, other, len)?;
    let run = &rows[rows.len() - len..];
    // the newest threshold the run has reached whose crossing message was handed over now: the first nudge at 4, a
    // repeat at 6 for a pair that did not move (#1222)
    DM_NUDGE_THRESHOLDS
        .iter()
        .rev()
        .filter(|t| len >= **t)
        .find_map(|t| {
            let crossing = run.iter().skip(*t - 1).find(|r| r.1 == peer)?;
            shown.contains(&crossing.0).then(|| (peer.to_string(), len))
        })
}

/// The peer of `me` in a run of `len` messages by `last` and `other`: `None` when the run is too short, `me` is not
/// one of the two, or the peer's name is not valid.
fn exchange_peer<'a>(me: &str, last: &'a str, other: &'a str, len: usize) -> Option<&'a str> {
    let peer = match (last == me, other == me) {
        (true, _) => other,
        (_, true) => last,
        _ => return None,
    };
    (len >= DM_NUDGE_MESSAGES && valid_name(peer)).then_some(peer)
}

/// One message row `(seq, sender, body)` as the nudge reads it.
type Row<'a> = (i64, &'a str, &'a str);

/// Whether `row` is `speaker`'s `need-info #ask:` (`need`) or `info #ask:` (not `need`) message.
fn is_clarification_of(row: &Row, speaker: &str, need: bool, ask: i64) -> bool {
    row.1 == speaker
        && matches!(crate::domain::parse_clarification(row.2), Some((n, a, _)) if n == need && a == ask)
}

/// Whether `between` (the rows after the peer's first need-info and before its next) holds `me`'s info for `ask` and
/// no second need-info from `peer`.
fn is_second_round(between: &[Row], me: &str, peer: &str, ask: i64) -> bool {
    between
        .iter()
        .any(|r| is_clarification_of(r, me, false, ask))
        && !between
            .iter()
            .any(|r| is_clarification_of(r, peer, true, ask))
}

/// The index of the peer's first need-info when `rows[i]` is the peer's second need-info of one ask after `me`'s
/// info (the peer is the sender of `rows[i]`), `None` otherwise.
fn second_round_start(rows: &[Row], i: usize, me: &str) -> Option<usize> {
    let (_, peer, body) = rows[i];
    let (true, ask, _) = crate::domain::parse_clarification(body)? else {
        return None;
    };
    // the peer's first need-info for this ask, and my info after it
    let first = rows[..i]
        .iter()
        .position(|r| is_clarification_of(r, peer, true, ask))?;
    is_second_round(&rows[first + 1..i], me, peer, ask).then_some(first)
}

/// The second need-info round of one ask between `me` and a peer (#1223), from a room's newest messages as
/// `(seq, sender, body)` in order and the `seq`s handed to `me` just now: the peer and the number of messages the two
/// sent from the first need-info through the second. The structured words decide, never the prose: the peer's
/// `need-info #N:` and `me`'s `info #N:` for the same ask N, then the peer's second `need-info #N:`, which must be
/// among `shown`. It is the pair's first such second round in the window, so it is handed over once and a third round
/// does not trigger again. Pure, like `crossing_exchange`.
pub fn clarification_round(me: &str, rows: &[Row], shown: &[i64]) -> Option<(String, usize)> {
    let mut done: Vec<&str> = Vec::new();
    for (i, (seq, peer, _)) in rows.iter().enumerate() {
        if *peer == me || done.contains(peer) {
            continue;
        }
        let Some(first) = second_round_start(rows, i, me) else {
            continue;
        };
        done.push(peer);
        if shown.contains(seq) && valid_name(peer) {
            let n = rows[first..=i]
                .iter()
                .filter(|r| r.1 == me || r.1 == *peer)
                .count();
            return Some((peer.to_string(), n));
        }
    }
    None
}

/// Which rule produced a dm nudge (#2123): the 4-message rule answers first, so a clarification loop whose pair already
/// sent 4 messages is named `crossing_exchange`. The word is the stable marker the nudge line ends with, so a run's
/// stream says which rule fired.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DmTrigger {
    /// `crossing_exchange`: a long two-member exchange.
    CrossingExchange,
    /// `clarification_round`: the second need-info round of one ask.
    ClarificationRound,
}

impl DmTrigger {
    /// The marker word: a fixed lower-case name, never message text.
    pub fn word(self) -> &'static str {
        match self {
            Self::CrossingExchange => "crossing_exchange",
            Self::ClarificationRound => "clarification_round",
        }
    }
}

/// Whether `me` is to be shown the dm nudge for the messages handed to it: a long two-member exchange
/// (`crossing_exchange`) or the second need-info round of one ask (`clarification_round`), from a room's newest
/// messages as `(seq, sender, body)`: the peer, the count and the rule that fired. One answer, so a handover that
/// carries both prints one line.
pub fn dm_nudge(
    me: &str,
    rows: &[(i64, &str, &str)],
    shown: &[i64],
) -> Option<(String, usize, DmTrigger)> {
    let pairs: Vec<(i64, &str)> = rows.iter().map(|r| (r.0, r.1)).collect();
    crossing_exchange(me, &pairs, shown)
        .map(|(p, n)| (p, n, DmTrigger::CrossingExchange))
        .or_else(|| {
            clarification_round(me, rows, shown).map(|(p, n)| (p, n, DmTrigger::ClarificationRound))
        })
}

/// The line that names the reply command on a message from a dm peer: the same words in the hook digest, `wait` and
/// `read`. A validated name only, never message text.
pub fn dm_reply_hint(peer: &str) -> String {
    format!("dm from {peer}: reply with klatch dm {peer} \"<text>\"")
}

/// The line that suggests moving a long two-member exchange to a dm: validated names, a count, a room and the marker
/// word of the rule that fired (#2123), so a run's stream shows which rule it was.
pub fn move_to_dm_nudge(peer: &str, n: usize, room: &str, trigger: DmTrigger) -> String {
    let word = trigger.word();
    format!(
        "klatch: you and {peer} exchanged {n} messages in {room}. Do this now: klatch dm {peer} \"<text>\" (send your next message there, not in {room}) [trigger={word}]"
    )
}

/// The room two members share: `dm.<a>.<b>` with the names sorted, or `dm.` and 16 hex digits of a hash of the
/// pair when that would not fit in a room name or when either name contains a dot (`valid_name` allows dots, so
/// the joined form would be the same for two different pairs, #2349). A pure function, so every caller agrees.
pub fn dm_room(a: &str, b: &str) -> String {
    let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
    let readable = format!("{DM_PREFIX}{lo}.{hi}");
    if !lo.contains('.') && !hi.contains('.') && valid_name(&readable) {
        return readable;
    }
    // FNV-1a over the pair, with a separator that no name contains
    let mut h: u64 = 0xcbf29ce484222325;
    for byte in lo.bytes().chain(std::iter::once(b'\n')).chain(hi.bytes()) {
        h = (h ^ u64::from(byte)).wrapping_mul(0x100000001b3);
    }
    format!("{DM_PREFIX}{h:016x}")
}

/// The other member of the direct-message room `room`, read from its name, for `me`, who is one of its two members
/// (#1192). `None` for any other room, for a room made with the short hashed name, and when the name does not settle
/// it (a member name with dots gets a hashed room, #2349). The room name is made by `dm`, and `dm.` is reserved, so the
/// peer is a valid member name.
pub fn dm_peer_in_room(me: &str, room: &str) -> Option<String> {
    let rest = room.strip_prefix(DM_PREFIX)?;
    let before = rest
        .strip_suffix(&format!(".{me}"))
        .filter(|p| !p.is_empty());
    let after = rest
        .strip_prefix(&format!("{me}."))
        .filter(|p| !p.is_empty());
    let peer = match (before, after) {
        (Some(p), None) | (None, Some(p)) => p,
        _ => return None,
    };
    let sorted = dm_room(me, peer) == room;
    (valid_name(peer) && sorted).then(|| peer.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_run_is_the_newest_stretch_sent_by_only_two_members() {
        let run = |senders: &[&'static str]| exchange_run(senders);
        assert_eq!(
            run(&["cy", "ann", "bo", "ann", "bo"]),
            Some(("bo", "ann", 4))
        );
        assert_eq!(run(&["ann", "bo", "cy", "bo"]), Some(("bo", "cy", 3)));
    }

    #[test]
    fn no_run_when_one_member_sent_them_all_or_there_are_none() {
        assert_eq!(exchange_run(&["ann", "ann", "ann"]), None);
        assert_eq!(exchange_run(&[]), None);
    }

    /// `crossing_exchange` with the peer's name and the run length written as a pair, or `None`.
    fn crossing(me: &str, rows: &[(i64, &str)], shown: &[i64]) -> Option<(&'static str, usize)> {
        let hit = crossing_exchange(me, rows, shown)?;
        let name = ["ann", "bo"].into_iter().find(|n| *n == hit.0)?;
        Some((name, hit.1))
    }

    #[test]
    fn the_nudge_belongs_to_the_message_that_crosses_the_threshold() {
        let rows = [(1, "bo"), (2, "ann"), (3, "bo"), (4, "ann"), (5, "bo")];
        // ann is handed bo's 3 and 5; the 4th place of the run is ann's own, so 5 is the crossing message
        assert_eq!(crossing("ann", &rows, &[1, 3, 5]), Some(("bo", 5)));
        assert_eq!(crossing("ann", &rows, &[1, 3]), None);
        // bo is handed only ann's: the 4th place is ann's message 4
        assert_eq!(crossing("bo", &rows, &[2, 4]), Some(("ann", 5)));
    }

    #[test]
    fn a_stranger_or_a_short_run_gets_no_nudge() {
        let rows = [(1, "bo"), (2, "ann"), (3, "bo"), (4, "ann"), (5, "bo")];
        assert_eq!(crossing("cy", &rows, &[1, 2, 3, 4, 5]), None);
        assert_eq!(crossing("ann", &rows[..3], &[1, 3]), None);
    }

    fn alternating(n: i64) -> Vec<(i64, &'static str)> {
        (1..=n)
            .map(|i| (i, if i % 2 == 1 { "ann" } else { "bo" }))
            .collect()
    }

    #[test]
    fn a_pair_still_exchanging_at_six_crosses_a_second_threshold() {
        let rows = alternating(7);
        // ann is handed bo's 6: the 6th place of the run is bo's, so it is the second crossing
        assert_eq!(crossing("ann", &rows[..6], &[6]), Some(("bo", 6)));
        assert_eq!(crossing("ann", &rows[..5], &[4]), Some(("bo", 5)));
        // bo is handed ann's 7: the 6th place is bo's own, so ann's 7 is the crossing message for bo
        assert_eq!(crossing("bo", &rows, &[7]), Some(("ann", 7)));
    }

    #[test]
    fn a_message_past_the_threshold_that_is_not_the_crossing_one_does_not_repeat_it() {
        let rows = alternating(7);
        assert_eq!(crossing("ann", &rows, &[]), None);
        assert_eq!(crossing("ann", &alternating(8), &[8]), None);
        assert_eq!(crossing("bo", &rows[..6], &[3]), None);
    }

    fn talk<'a>(turns: &[(&'a str, &'a str)]) -> Vec<(i64, &'a str, &'a str)> {
        turns
            .iter()
            .enumerate()
            .map(|(i, (who, body))| (i as i64 + 1, *who, *body))
            .collect()
    }

    /// `clarification_round` with the peer's name read back as `helper` or `None`.
    fn round(me: &str, rows: &[(i64, &str, &str)], shown: &[i64]) -> Option<usize> {
        let (peer, n) = clarification_round(me, rows, shown)?;
        assert_eq!(peer, "helper");
        Some(n)
    }

    fn three_turns() -> Vec<(i64, &'static str, &'static str)> {
        talk(&[
            ("helper", "need-info #7: which court?"),
            ("alpha", "info #7: the high court"),
            ("helper", "need-info #7: which year?"),
        ])
    }

    #[test]
    fn the_second_need_info_round_of_one_ask_nudges_the_recipient_once() {
        let rows = three_turns();
        assert_eq!(round("alpha", &rows, &[3]), Some(3));
        // not before it is handed over, and not to the sender
        assert_eq!(round("alpha", &rows, &[1]), None);
        assert_eq!(round("helper", &rows, &[2, 3]), None);
        // the first round alone is not enough
        assert_eq!(round("alpha", &rows[..1], &[1]), None);
    }

    #[test]
    fn a_third_round_is_not_the_trigger_again() {
        let mut more = three_turns();
        more.push((4, "alpha", "info #7: 2024"));
        more.push((5, "helper", "need-info #7: and the docket?"));
        assert_eq!(round("alpha", &more, &[5]), None);
        assert_eq!(round("alpha", &more, &[3, 5]), Some(3));
    }

    #[test]
    fn the_second_round_nudges_when_the_agents_write_a_round_note_as_they_do_in_real_runs() {
        // lines in the shape the real runs of 2026-11-21 had (#1255): the same ask number each round, a note before the colon
        let rows = [
            (1, "helper", "need-info #1 (round 1 of 2): which court?"),
            (2, "alpha", "info #1 (answer 1): the district court"),
            (
                3,
                "helper",
                "need-info #1 (round 2 of 2): and the docket number?",
            ),
        ];
        assert_eq!(
            clarification_round("alpha", &rows, &[3]),
            Some(("helper".to_string(), 3))
        );
        // the note does not turn prose into a structured word
        let prose = [
            (1, "helper", "need-info #1 (round 1): which court?"),
            (2, "alpha", "info #1 (answer 1): the district court"),
            (
                3,
                "helper",
                "I might say need-info #1 (round 2): and the docket?",
            ),
        ];
        assert_eq!(clarification_round("alpha", &prose, &[3]), None);
    }

    #[test]
    fn the_clarification_trigger_needs_one_ask_one_pair_and_the_forms() {
        let other_ask = talk(&[
            ("helper", "need-info #7: a?"),
            ("alpha", "info #7: x"),
            ("helper", "need-info #8: b?"),
        ]);
        assert_eq!(clarification_round("alpha", &other_ask, &[3]), None);
        let no_info = talk(&[
            ("helper", "need-info #7: a?"),
            ("helper", "need-info #7: b?"),
        ]);
        assert_eq!(clarification_round("alpha", &no_info, &[2]), None);
        let third = talk(&[
            ("helper", "need-info #7: a?"),
            ("cy", "info #7: x"),
            ("helper", "need-info #7: b?"),
        ]);
        assert_eq!(clarification_round("alpha", &third, &[3]), None);
        let prose = talk(&[
            ("helper", "I could say need-info #7: a?"),
            ("alpha", "info #7: x"),
            ("helper", "need-info #7: b?"),
        ]);
        assert_eq!(clarification_round("alpha", &prose, &[3]), None);
        let rev = talk(&[
            ("alpha", "need-info #7: a?"),
            ("helper", "info #7: x"),
            ("alpha", "need-info #7: b?"),
        ]);
        assert_eq!(
            clarification_round("helper", &rev, &[3]),
            Some(("alpha".to_string(), 3))
        );
    }

    #[test]
    fn dm_nudge_takes_either_rule() {
        let rows = talk(&[
            ("helper", "need-info #7: a?"),
            ("alpha", "info #7: x"),
            ("helper", "need-info #7: b?"),
        ]);
        assert_eq!(
            dm_nudge("alpha", &rows, &[3]),
            Some(("helper".to_string(), 3, DmTrigger::ClarificationRound))
        );
        let long = talk(&[("ann", "a"), ("bo", "b"), ("ann", "c"), ("bo", "d")]);
        assert_eq!(
            dm_nudge("ann", &long, &[4]),
            Some(("bo".to_string(), 4, DmTrigger::CrossingExchange))
        );
        assert_eq!(dm_nudge("ann", &long, &[]), None);
    }

    #[test]
    fn the_nudge_is_an_imperative_with_the_exact_command() {
        let line = move_to_dm_nudge("bob", 4, "lobby", DmTrigger::CrossingExchange);
        assert_eq!(
            line,
            "klatch: you and bob exchanged 4 messages in lobby. Do this now: klatch dm bob \"<text>\" (send your next message there, not in lobby) [trigger=crossing_exchange]"
        );
        assert!(!line.contains('\n'));
    }

    #[test]
    fn the_line_ends_with_a_marker_word_naming_the_trigger_that_fired_it() {
        let line = move_to_dm_nudge("bob", 3, "lobby", DmTrigger::ClarificationRound);
        assert!(line.ends_with(" [trigger=clarification_round]"), "{line}");
        assert!(line.starts_with("klatch: you and bob exchanged 3 messages in lobby. "));
        assert!(!line.contains('\n'));
    }

    #[test]
    fn four_messages_that_include_a_second_round_name_the_four_message_trigger() {
        // the real loop of #1255: a seeking line first, so the 4-message rule answers before the round rule
        let rows = talk(&[
            ("alpha", "seeking: a helper"),
            ("helper", "need-info #1: which court?"),
            ("alpha", "info #1: the high court"),
            ("helper", "need-info #1: which year?"),
        ]);
        assert_eq!(
            dm_nudge("alpha", &rows, &[4]),
            Some(("helper".to_string(), 4, DmTrigger::CrossingExchange))
        );
    }

    #[test]
    fn the_help_lines_are_fixed_templates() {
        assert_eq!(
            dm_reply_hint("bob"),
            "dm from bob: reply with klatch dm bob \"<text>\""
        );
    }

    #[test]
    fn the_peer_is_read_from_the_room_name_for_either_side() {
        let peer = |me, room| dm_peer_in_room(me, room);
        assert_eq!(peer("bob", "dm.alice.bob").as_deref(), Some("alice"));
        assert_eq!(peer("alice", "dm.alice.bob").as_deref(), Some("bob"));
    }

    #[test]
    fn no_peer_for_a_stranger_another_room_or_a_hashed_name() {
        assert_eq!(dm_peer_in_room("carol", "dm.alice.bob"), None);
        assert_eq!(dm_peer_in_room("bob", "lobby"), None);
        assert_eq!(dm_peer_in_room("bob", "dm.0123456789abcdef"), None);
    }

    #[test]
    fn no_peer_when_the_name_does_not_settle_it() {
        assert_eq!(dm_peer_in_room("a", "dm.a.a.a"), None);
    }

    #[test]
    fn either_side_gets_the_same_room() {
        assert_eq!(dm_room("alice", "bob"), "dm.alice.bob");
        assert_eq!(dm_room("bob", "alice"), "dm.alice.bob");
    }

    #[test]
    fn long_names_fall_back_to_a_stable_short_room() {
        let (a, b) = ("a".repeat(40), "b".repeat(40));
        let room = dm_room(&a, &b);
        assert!(valid_name(&room) && room.starts_with(DM_PREFIX), "{room}");
        assert_eq!(room, dm_room(&b, &a));
        assert_ne!(room, dm_room(&a, &"c".repeat(40)));
    }

    #[test]
    fn pairs_whose_dotted_names_join_alike_get_different_rooms() {
        // (a.b, c) and (a, b.c) both joined to dm.a.b.c before #2349
        let (x, y) = (dm_room("a.b", "c"), dm_room("a", "b.c"));
        assert_ne!(x, y);
        // the case where the pairs share a member
        assert_ne!(dm_room("b.c.b", "c.b"), dm_room("b.c", "b.c.b"));
        for r in [&x, &y] {
            assert!(valid_name(r) && r.starts_with(DM_PREFIX), "{r}");
            assert_eq!(r.len(), DM_PREFIX.len() + 16, "{r}");
            assert!(!r[DM_PREFIX.len()..].contains('.'), "{r}");
        }
        assert_eq!(dm_room("a.b", "c"), dm_room("c", "a.b"));
    }

    #[test]
    fn a_dotted_pair_has_no_peer_in_its_room_name() {
        assert_eq!(dm_peer_in_room("a.b", &dm_room("a.b", "c")), None);
        assert_eq!(dm_peer_in_room("c", &dm_room("a.b", "c")), None);
    }

    #[test]
    fn a_pair_without_dots_keeps_its_readable_room() {
        assert_eq!(dm_room("alice", "bob"), "dm.alice.bob");
        assert_eq!(dm_room("a-1", "b_2"), "dm.a-1.b_2");
    }

    #[test]
    fn a_pair_is_not_confused_with_a_shifted_pair() {
        let long = "x".repeat(30);
        assert_ne!(
            dm_room(&format!("{long}a"), &format!("b{long}")),
            dm_room(&long, &format!("ab{long}"))
        );
    }
}

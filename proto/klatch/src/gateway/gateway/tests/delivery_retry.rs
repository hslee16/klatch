//! Internal delivery tracking and its retry ladder (#2769), driven with a clock the test sets and a wake port that only
//! records calls: no wake path starts and nothing sleeps.

use super::*;
use crate::domain::DeclaredHarness;
use crate::gateway::WakePort;
use std::cell::{Cell, RefCell};

const ROOM: &str = "dm.alice.bob";
const T0: i64 = 1_000;

#[derive(Default)]
struct Calls(RefCell<Vec<(String, String, i64)>>);

impl WakePort for Calls {
    fn rewake(&self, room: &str, recipient: &str, seq: i64) -> crate::domain::Result<()> {
        self.0
            .borrow_mut()
            .push((room.into(), recipient.into(), seq));
        Ok(())
    }
}

fn issue(g: &Gateway<SpyStore>, member: &str, harness: DeclaredHarness) {
    let spec = CredentialSpec {
        member,
        clearance: "internal",
        ttl: 1_000_000,
        max_life: None,
        parent: None,
    };
    g.admin_issue_credential_declaring(&admin(), &spec, Some(harness))
        .unwrap();
}

/// alice has dm'd bob at T0; bob's harness is the one given.
fn dm_to(harness: DeclaredHarness) -> (Gateway<SpyStore>, Rc<Cell<i64>>) {
    let (g, t) = timed();
    issue(&g, "bob", harness);
    g.dm(&alice(), "bob", "ping", None).unwrap();
    (g, t)
}

fn run_at(g: &Gateway<SpyStore>, t: &Rc<Cell<i64>>, after: i64, calls: &Calls) -> usize {
    t.set(T0 + after);
    g.retry_due_with(calls).unwrap()
}

fn rows(g: &Gateway<SpyStore>) -> Vec<(i64, String)> {
    g.store
        .attempts_of(ROOM, 1, "bob")
        .unwrap()
        .into_iter()
        .map(|r| (r.attempt, r.outcome))
        .collect()
}

#[test]
fn an_idle_watcher_member_gets_three_rewakes_at_the_due_times_and_the_sender_one_line() {
    let (g, t) = dm_to(DeclaredHarness::ClaudeCode);
    let calls = Calls::default();
    // the first run starts the tracking window at "now", so it covers mail posted after it: run once before the post
    // is not possible here, so the window is opened first
    g.store.policy_set("delivery:since", Some("0"), T0).unwrap();
    assert_eq!(run_at(&g, &t, 119, &calls), 0);
    assert!(calls.0.borrow().is_empty());
    assert_eq!(run_at(&g, &t, 120, &calls), 1);
    assert_eq!(
        run_at(&g, &t, 120, &calls),
        0,
        "the same rung falls due once"
    );
    assert_eq!(calls.0.borrow().len(), 1);
    assert_eq!(run_at(&g, &t, 359, &calls), 0);
    assert_eq!(run_at(&g, &t, 360, &calls), 1);
    assert_eq!(run_at(&g, &t, 900, &calls), 1);
    assert_eq!(
        calls.0.borrow().iter().map(|c| c.2).collect::<Vec<_>>(),
        vec![1, 1, 1],
        "three re-wakes, each of message 1"
    );
    assert!(
        calls.0.borrow().iter().all(|c| c.0 == ROOM && c.1 == "bob"),
        "only the recipient is woken"
    );
    assert!(g.delivery_lines(ROOM, "alice").unwrap().is_empty());
    assert_eq!(run_at(&g, &t, 901, &calls), 1, "the resolution row");
    let line = g.delivery_lines(ROOM, "alice").unwrap();
    assert_eq!(
        line,
        vec!["your dm #1 to bob was not acted on after 3 tries over 15 minutes (bob did not act on it). Try another member, or use klatch ask so the board carries it.".to_string()]
    );
    assert!(g.delivery_lines(ROOM, "alice").unwrap().is_empty(), "once");
    assert!(g.delivery_lines(ROOM, "bob").unwrap().is_empty());
    assert_eq!(run_at(&g, &t, 2_000, &calls), 0, "the resolution is final");
    assert_eq!(rows(&g).len(), 4);
}

#[test]
fn a_codex_member_gets_no_wake_and_the_sender_hears_at_two_minutes() {
    let (g, t) = dm_to(DeclaredHarness::Codex);
    g.store.policy_set("delivery:since", Some("0"), T0).unwrap();
    let calls = Calls::default();
    assert_eq!(run_at(&g, &t, 119, &calls), 0);
    assert_eq!(run_at(&g, &t, 120, &calls), 1);
    let line = g.delivery_lines(ROOM, "alice").unwrap();
    assert_eq!(line.len(), 1);
    assert!(
        line[0].contains("bob has no way to be woken while idle"),
        "{line:?}"
    );
    assert!(calls.0.borrow().is_empty(), "nothing to wake");
    assert!(g.delivery_lines(ROOM, "bob").unwrap().is_empty());
}

#[test]
fn a_member_that_reads_at_seven_minutes_gets_two_rungs_and_no_line() {
    let (g, t) = dm_to(DeclaredHarness::ClaudeCode);
    g.store.policy_set("delivery:since", Some("0"), T0).unwrap();
    let calls = Calls::default();
    run_at(&g, &t, 120, &calls);
    run_at(&g, &t, 360, &calls);
    t.set(T0 + 420);
    g.read(&bob(), ROOM, true).unwrap();
    run_at(&g, &t, 900, &calls);
    run_at(&g, &t, 1_000, &calls);
    assert_eq!(calls.0.borrow().len(), 2);
    assert!(g.delivery_lines(ROOM, "alice").unwrap().is_empty());
    let outcomes = rows(&g);
    assert_eq!(outcomes.last().unwrap(), &(4, "closed:read".to_string()));
}

#[test]
fn a_post_by_the_recipient_moves_nothing_and_a_wake_pointer_never_counts_as_delivered() {
    let (g, t) = dm_to(DeclaredHarness::ClaudeCode);
    g.store.policy_set("delivery:since", Some("0"), T0).unwrap();
    let calls = Calls::default();
    run_at(&g, &t, 120, &calls);
    // the watcher pointed at it (its own cursor), which is a transport write and not a read or a wait
    g.wake_mark(&bob(), ROOM).unwrap();
    t.set(T0 + 200);
    g.dm(&bob(), "alice", "reply on another topic", None)
        .unwrap();
    run_at(&g, &t, 360, &calls);
    assert_eq!(calls.0.borrow().len(), 2, "the second rung still runs");
}

#[test]
fn a_mention_is_tracked_and_chatter_is_not() {
    let (g, t) = timed();
    issue(&g, "bob", DeclaredHarness::ClaudeCode);
    g.join(&alice(), "lobby").unwrap();
    g.join(&bob(), "lobby").unwrap();
    g.store.policy_set("delivery:since", Some("0"), T0).unwrap();
    g.post(&alice(), "lobby", "no one in particular").unwrap();
    g.post(&alice(), "lobby", "please look @bob").unwrap();
    let calls = Calls::default();
    run_at(&g, &t, 120, &calls);
    let woke: Vec<i64> = calls.0.borrow().iter().map(|c| c.2).collect();
    assert_eq!(woke, vec![2], "only the mention");
}

#[test]
fn a_second_message_due_inside_the_wake_spacing_waits_for_it() {
    let (g, t) = dm_to(DeclaredHarness::ClaudeCode);
    g.store.policy_set("delivery:since", Some("0"), T0).unwrap();
    let calls = Calls::default();
    run_at(&g, &t, 120, &calls);
    t.set(T0 + 130);
    g.dm(&alice(), "bob", "another", None).unwrap();
    // message 2 (posted at +130) has its first rung at +250, 130 s after bob was woken for message 1
    run_at(&g, &t, 250, &calls);
    assert_eq!(calls.0.borrow().len(), 1, "inside the 5 minute spacing");
    run_at(&g, &t, 421, &calls);
    assert!(calls.0.borrow().iter().any(|c| c.2 == 2));
}

#[test]
fn a_recipient_that_is_parked_waits_and_a_done_recipient_is_not_retried() {
    let (g, t) = dm_to(DeclaredHarness::ClaudeCode);
    g.store.policy_set("delivery:since", Some("0"), T0).unwrap();
    g.set_status(&bob(), ROOM, "done").unwrap();
    let calls = Calls::default();
    run_at(&g, &t, 120, &calls);
    assert!(calls.0.borrow().is_empty());
    assert_eq!(rows(&g), vec![(4, "closed:gone".to_string())]);
}

/// alice has dm'd bob (message 1); at T0+60 `who` posts `body` in the dm, and the ladder runs to past its end.
fn after_a_word(
    harness: DeclaredHarness,
    who: &Principal,
    body: &str,
) -> (Gateway<SpyStore>, Calls) {
    let (g, t) = dm_to(harness);
    g.store.policy_set("delivery:since", Some("0"), T0).unwrap();
    t.set(T0 + 60);
    g.post(who, ROOM, body).unwrap();
    let calls = Calls::default();
    for after in [120, 360, 900, 901] {
        run_at(&g, &t, after, &calls);
    }
    (g, calls)
}

#[test]
fn a_message_the_recipient_answered_is_not_retried_and_nobody_is_told() {
    for body in [
        "answer to #1: yes",
        "declined #1 busy: later",
        "need-info #1: which one",
    ] {
        for harness in [DeclaredHarness::ClaudeCode, DeclaredHarness::Codex] {
            let (g, calls) = after_a_word(harness, &bob(), body);
            assert!(calls.0.borrow().iter().all(|c| c.2 != 1), "{body}");
            assert_eq!(rows(&g), vec![(4, "closed:answered".to_string())], "{body}");
            assert!(
                g.delivery_lines(ROOM, "alice").unwrap().is_empty(),
                "{body}"
            );
        }
    }
}

#[test]
fn a_message_its_sender_closed_is_not_retried_and_nobody_is_told() {
    let (g, calls) = after_a_word(
        DeclaredHarness::ClaudeCode,
        &alice(),
        "closed #1 unresolved",
    );
    assert!(calls.0.borrow().iter().all(|c| c.2 != 1));
    assert_eq!(rows(&g), vec![(4, "closed:answered".to_string())]);
    assert!(g.delivery_lines(ROOM, "alice").unwrap().is_empty());
}

#[test]
fn a_word_about_another_number_or_from_the_wrong_side_ends_nothing() {
    for (who, body) in [
        (bob(), "answer to #9: not this one"),
        // the asker's answer to its own message is not the recipient acting on it
        (alice(), "answer to #1: never mind"),
        // only the asker closes
        (bob(), "closed #1"),
    ] {
        let (g, calls) = after_a_word(DeclaredHarness::ClaudeCode, &who, body);
        assert_eq!(
            calls.0.borrow().iter().filter(|c| c.2 == 1).count(),
            3,
            "{body}"
        );
        assert_eq!(g.delivery_lines(ROOM, "alice").unwrap().len(), 1, "{body}");
    }
}

#[test]
fn an_answer_the_asker_closed_on_is_not_retried() {
    let (g, t) = timed();
    issue(&g, "bob", DeclaredHarness::ClaudeCode);
    g.join(&alice(), "lobby").unwrap();
    g.join(&bob(), "lobby").unwrap();
    g.store.policy_set("delivery:since", Some("0"), T0).unwrap();
    g.post(&bob(), "lobby", "ask: review it").unwrap();
    g.post(&alice(), "lobby", "answer to #1: done @bob")
        .unwrap();
    g.post(&bob(), "lobby", "closed #1 ok").unwrap();
    let calls = Calls::default();
    run_at(&g, &t, 120, &calls);
    assert!(calls.0.borrow().is_empty(), "{:?}", calls.0.borrow());
    assert_eq!(
        g.store.attempts_of("lobby", 2, "bob").unwrap()[0].outcome,
        "closed:answered"
    );
}

/// bob posts `first` in the lobby (message 1) and alice posts `reply` (message 2) with no `@`; returns who was woken
/// for which message by the first rung.
fn woken_by_a_plain_reply(first: &str, reply: &str) -> Vec<(String, String, i64)> {
    let (g, t) = timed();
    issue(&g, "bob", DeclaredHarness::ClaudeCode);
    g.join(&alice(), "lobby").unwrap();
    g.join(&bob(), "lobby").unwrap();
    g.store.policy_set("delivery:since", Some("0"), T0).unwrap();
    g.store
        .policy_set("delivery:reply-since", Some("0"), T0)
        .unwrap();
    g.post(&bob(), "lobby", first).unwrap();
    g.post(&alice(), "lobby", reply).unwrap();
    let calls = Calls::default();
    run_at(&g, &t, 120, &calls);
    calls.0.take()
}

#[test]
fn a_plain_reply_about_the_recipients_own_ask_or_question_is_retried() {
    for (first, reply) in [
        ("seeking: review it", "answer to #1: done"),
        ("seeking: review it", "need-info #1: which one"),
        ("seeking: review it", "declined #1 busy: later"),
        ("seeking: review it", "closed #1"),
        ("question: which port?", "answer to #1: 7878"),
    ] {
        assert_eq!(
            woken_by_a_plain_reply(first, reply),
            vec![("lobby".to_string(), "bob".to_string(), 2)],
            "{reply}"
        );
    }
}

#[test]
fn a_reply_word_on_a_line_that_is_not_an_ask_or_not_the_recipients_wakes_nobody() {
    for (first, reply) in [
        ("just talk", "answer to #1: done"),
        ("seeking: review it", "answer to #9: not yours"),
        ("seeking: review it", "answer to the question, done"),
    ] {
        assert!(woken_by_a_plain_reply(first, reply).is_empty(), "{reply}");
    }
}

#[test]
fn a_plain_reply_posted_before_the_first_run_that_tracks_replies_is_left_alone() {
    let (g, t) = timed();
    issue(&g, "bob", DeclaredHarness::ClaudeCode);
    g.join(&alice(), "lobby").unwrap();
    g.join(&bob(), "lobby").unwrap();
    // a store an older klatch has tracked for a while: it has the first key and not the second
    g.store.policy_set("delivery:since", Some("0"), T0).unwrap();
    g.post(&bob(), "lobby", "seeking: review it").unwrap();
    g.post(&alice(), "lobby", "answer to #1: done").unwrap();
    let calls = Calls::default();
    run_at(&g, &t, 900, &calls);
    run_at(&g, &t, 1_000, &calls);
    assert!(calls.0.borrow().is_empty(), "{:?}", calls.0.borrow());
    assert!(g.store.attempts_of("lobby", 2, "bob").unwrap().is_empty());
}

#[test]
fn old_mail_from_before_the_first_run_is_not_tracked() {
    let (g, t) = dm_to(DeclaredHarness::ClaudeCode);
    let calls = Calls::default();
    // the first run sets the window to its own time
    t.set(T0 + 130);
    g.retry_due_with(&calls).unwrap();
    run_at(&g, &t, 900, &calls);
    assert!(calls.0.borrow().is_empty());
    assert!(rows(&g).is_empty());
}

#[test]
fn a_hook_rung_prints_the_still_unread_line_once_and_never_for_a_message_already_read() {
    let (g, t) = dm_to(DeclaredHarness::ClaudeCode);
    let row = |attempt| crate::domain::delivery::AttemptRow {
        room: ROOM.into(),
        seq: 1,
        recipient: "bob".into(),
        attempt,
        ts: T0 + 360,
        path: "hook".into(),
        outcome: "tried".into(),
        told: false,
    };
    g.store.record_attempt(&row(2)).unwrap();
    t.set(T0 + 361);
    assert_eq!(
        g.delivery_lines(ROOM, "bob").unwrap(),
        vec!["still unread: message #1 from alice, posted 6m ago".to_string()]
    );
    assert!(g.delivery_lines(ROOM, "bob").unwrap().is_empty());
    g.store.record_attempt(&row(3)).unwrap();
    g.read(&bob(), ROOM, true).unwrap();
    assert!(g.delivery_lines(ROOM, "bob").unwrap().is_empty());
    assert!(g.delivery_lines(ROOM, "alice").unwrap().is_empty());
}

#[test]
fn the_sender_hook_digest_carries_the_end_of_ladder_line_once() {
    let (g, t) = dm_to(DeclaredHarness::Codex);
    g.store.policy_set("delivery:since", Some("0"), T0).unwrap();
    t.set(T0 + 130);
    let first = g.digest(&alice()).unwrap();
    let lines: Vec<&String> = first.rooms.iter().flat_map(|r| &r.asks_notes).collect();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].starts_with("your dm #1 to bob was not acted on"));
    t.set(T0 + 200);
    let again = g.digest(&alice()).unwrap();
    assert!(again.rooms.iter().all(|r| r.asks_notes.is_empty()));
    let to_bob = g.digest(&bob()).unwrap();
    assert!(to_bob.rooms.iter().all(|r| r.asks_notes.is_empty()));
}

/// The precondition ticket (#2769, hypothesis: the watcher follows default rooms and not `dm.*`): in code it does not
/// skip them. The rooms a watcher lists include the dm room and its summary counts the dm, so a missed wake on a dm is
/// not caused by room selection in the gateway.
#[test]
fn the_wake_lists_a_dm_room_and_counts_its_unread_message() {
    let (g, _t) = timed();
    g.dm(&alice(), "bob", "ping", None).unwrap();
    assert_eq!(g.rooms(&bob()).unwrap(), vec![ROOM.to_string()]);
    assert_eq!(g.wake_summary(&bob(), ROOM).unwrap(), (1, 1));
}

#[test]
fn the_eleventh_open_message_of_a_pair_is_not_tracked_and_closes_as_capped() {
    let (g, t) = dm_to(DeclaredHarness::ClaudeCode);
    for n in 2..=11 {
        g.dm(&alice(), "bob", &format!("ping {n}"), None).unwrap();
    }
    g.store.policy_set("delivery:since", Some("0"), T0).unwrap();
    let calls = Calls::default();
    run_at(&g, &t, 120, &calls);
    for seq in 1..=10 {
        let first = g.store.attempts_of(ROOM, seq, "bob").unwrap();
        assert_eq!(first.len(), 1, "message {seq} is tracked");
        assert_eq!(first[0].attempt, 1);
    }
    let eleventh = g.store.attempts_of(ROOM, 11, "bob").unwrap();
    assert_eq!(
        eleventh
            .iter()
            .map(|r| (r.attempt, r.outcome.as_str()))
            .collect::<Vec<_>>(),
        vec![(4, "closed:capped")]
    );
    assert!(
        g.delivery_lines(ROOM, "alice").unwrap().is_empty(),
        "the sender is told nothing"
    );
    run_at(&g, &t, 360, &calls);
    assert_eq!(
        g.store.attempts_of(ROOM, 11, "bob").unwrap().len(),
        1,
        "it stays untracked"
    );
}

#[test]
fn reading_frees_a_slot_for_the_pairs_next_message() {
    let (g, t) = dm_to(DeclaredHarness::ClaudeCode);
    for n in 2..=10 {
        g.dm(&alice(), "bob", &format!("ping {n}"), None).unwrap();
    }
    g.store.policy_set("delivery:since", Some("0"), T0).unwrap();
    let calls = Calls::default();
    run_at(&g, &t, 120, &calls);
    // ten are open; bob reads them all, then a new one arrives and falls due
    t.set(T0 + 200);
    g.read(&bob(), ROOM, true).unwrap();
    g.dm(&alice(), "bob", "ping 11", None).unwrap();
    run_at(&g, &t, 210, &calls);
    // message 11 is due at +320, and the wake spacing since bob was woken at +120 ends at +420
    run_at(&g, &t, 421, &calls);
    let eleventh = g.store.attempts_of(ROOM, 11, "bob").unwrap();
    assert_eq!(eleventh.len(), 1, "tracked once its first rung is due");
    assert_eq!(eleventh[0].outcome, "tried");
}

#[test]
fn the_cap_counts_a_pair_across_its_rooms() {
    let (g, t) = dm_to(DeclaredHarness::ClaudeCode);
    for n in 2..=10 {
        g.dm(&alice(), "bob", &format!("ping {n}"), None).unwrap();
    }
    g.store.policy_set("delivery:since", Some("0"), T0).unwrap();
    g.join(&bob(), "lobby").unwrap();
    g.join(&alice(), "lobby").unwrap();
    g.post(&alice(), "lobby", "@bob look").unwrap();
    let calls = Calls::default();
    run_at(&g, &t, 120, &calls);
    // the lobby mention is message 1 of the lobby, from the same sender: it counts against the same pair
    let lobby = g.store.attempts_of("lobby", 1, "bob").unwrap();
    assert_eq!(
        lobby.iter().map(|r| r.outcome.as_str()).collect::<Vec<_>>(),
        vec!["closed:capped"]
    );
}

#[test]
fn a_subagent_is_not_tracked_because_its_parent_reads_for_it() {
    let (g, t) = dm_to(DeclaredHarness::ClaudeCode);
    g.note_parent(&bob(), Some("carol")).unwrap();
    g.store.policy_set("delivery:since", Some("0"), T0).unwrap();
    let calls = Calls::default();
    run_at(&g, &t, 120, &calls);
    run_at(&g, &t, 900, &calls);
    run_at(&g, &t, 901, &calls);
    assert!(calls.0.borrow().is_empty(), "no wake for a subagent");
    assert!(rows(&g).is_empty(), "and nothing is written");
    assert!(g.delivery_lines(ROOM, "alice").unwrap().is_empty());
}

#[test]
fn a_member_with_no_parent_noted_is_tracked_as_before() {
    let (g, t) = dm_to(DeclaredHarness::ClaudeCode);
    g.note_parent(&bob(), None).unwrap();
    g.store.policy_set("delivery:since", Some("0"), T0).unwrap();
    let calls = Calls::default();
    run_at(&g, &t, 120, &calls);
    assert_eq!(calls.0.borrow().len(), 1);
}

#[test]
fn finished_trackings_are_pruned_after_a_week_and_never_tracked_again() {
    let (g, t) = dm_to(DeclaredHarness::Codex);
    g.store.policy_set("delivery:since", Some("0"), T0).unwrap();
    let calls = Calls::default();
    run_at(&g, &t, 120, &calls);
    assert_eq!(rows(&g).len(), 1, "the closing row of a no-path member");
    let week = crate::domain::delivery::PRUNE_AFTER_SECS;
    run_at(&g, &t, 120 + week, &calls);
    assert_eq!(rows(&g).len(), 1, "still inside the week");
    run_at(&g, &t, 121 + week, &calls);
    assert!(rows(&g).is_empty(), "pruned");
    assert_eq!(
        run_at(&g, &t, 200 + week, &calls),
        0,
        "and never picked up again"
    );
    assert!(rows(&g).is_empty());
}

mod retry_path {
    use super::super::super::delivery_retry::path_of_row;
    use crate::domain::delivery::Path;
    use crate::harness::{
        CLAUDE_CODE_BETA, CLAUDE_CODE_CHANNELS, CODEX_WAKE, GENERIC_WAKE, WakePath,
    };

    #[test]
    fn a_channel_default_is_retried_by_re_emitting_on_the_channel() {
        assert_eq!(path_of_row(&CLAUDE_CODE_CHANNELS), Path::Channel);
    }

    #[test]
    fn the_watcher_default_stays_the_watcher() {
        assert_eq!(path_of_row(&CLAUDE_CODE_BETA), Path::Watcher);
    }

    #[test]
    fn rows_that_wake_nothing_have_no_path() {
        assert_eq!(path_of_row(&CODEX_WAKE), Path::None);
        assert_eq!(path_of_row(&GENERIC_WAKE), Path::None);
    }

    #[test]
    fn a_default_that_does_not_wake_idle_falls_back_to_a_waking_fallback() {
        let mut row = CLAUDE_CODE_CHANNELS;
        row.wakes_idle = false;
        row.fallback = Some(WakePath::WakeWatcher);
        assert_eq!(path_of_row(&row), Path::Watcher);
    }
}

use super::*;
use crate::domain::Attribution;

fn msg(sender: &str, body: &str) -> Message {
    Message {
        id: "x".into(),
        seq: 7,
        sender: sender.into(),
        attribution: Attribution::Unattributed,
        label: "public".into(),
        body: body.into(),
        ts: 1_000,
        kind: None,
        payload: None,
        advisory: false,
        scope: None,
        refs: Vec::new(),
    }
}

fn kind(m: &Message, recipient: &str, dm: bool, author: Option<&str>) -> Option<TrackKind> {
    track_kind(&Facts {
        message: m,
        recipient,
        dm_room: dm,
        ask_author: author,
    })
}

#[test]
fn a_dm_a_question_to_you_a_mention_and_a_reply_to_your_ask_are_tracked() {
    assert_eq!(kind(&msg("a", "hi"), "b", true, None), Some(TrackKind::Dm));
    assert_eq!(
        kind(&msg("a", "question: @b where is it?"), "b", false, None),
        Some(TrackKind::Question)
    );
    assert_eq!(
        kind(&msg("a", "look @b please"), "b", false, None),
        Some(TrackKind::Mention)
    );
    assert_eq!(
        kind(&msg("a", "answer to #3: yes"), "b", false, Some("b")),
        Some(TrackKind::Reply)
    );
    assert_eq!(
        kind(&msg("a", "closed #3 ok"), "b", false, Some("b")),
        Some(TrackKind::Reply)
    );
}

#[test]
fn chatter_a_topic_question_a_reply_to_someone_elses_ask_and_your_own_post_are_not() {
    assert_eq!(kind(&msg("a", "hello all"), "b", false, None), None);
    assert_eq!(
        kind(&msg("a", "question: who knows?"), "b", false, None),
        None
    );
    assert_eq!(
        kind(&msg("a", "answer to #3: yes"), "b", false, Some("c")),
        None
    );
    assert_eq!(kind(&msg("b", "note to self @b"), "b", false, None), None);
    assert_eq!(kind(&msg("b", "hi"), "b", true, None), None, "no self dm");
    assert_eq!(
        kind(&msg("a", "mail@bob.example"), "bob", false, None),
        None
    );
}

#[test]
fn a_question_to_another_member_that_mentions_you_is_a_mention() {
    let m = msg("a", "question: @c ask @b too");
    assert_eq!(kind(&m, "c", false, None), Some(TrackKind::Question));
    assert_eq!(kind(&m, "b", false, None), Some(TrackKind::Mention));
}

fn input(path: Path) -> Input {
    Input {
        posted: 1_000,
        state: State::default(),
        answered: false,
        path,
        rungs_done: 0,
        closed: false,
        parked_until: None,
        gone: false,
    }
}

#[test]
fn the_ladder_is_fixed_at_two_six_and_fifteen_minutes() {
    assert_eq!(RETRY_RUNG_SECS, [120, 360, 900]);
}

#[test]
fn rung_one_falls_due_at_120_seconds_exactly() {
    let i = input(Path::Watcher);
    assert_eq!(next_step(&i, 1_000 + 119), Step::Wait { until: 1_120 });
    assert_eq!(
        next_step(&i, 1_000 + 120),
        Step::Rung {
            n: 1,
            path: Path::Watcher,
            reworded: false
        }
    );
}

#[test]
fn rung_two_and_three_fall_due_at_360_and_900_seconds() {
    let mut i = input(Path::Watcher);
    i.rungs_done = 1;
    assert_eq!(next_step(&i, 1_000 + 359), Step::Wait { until: 1_360 });
    assert!(matches!(
        next_step(&i, 1_000 + 360),
        Step::Rung { n: 2, .. }
    ));
    i.rungs_done = 2;
    assert_eq!(next_step(&i, 1_000 + 899), Step::Wait { until: 1_900 });
    assert!(matches!(
        next_step(&i, 1_000 + 900),
        Step::Rung { n: 3, .. }
    ));
}

#[test]
fn after_the_third_rung_a_message_nobody_took_in_resolves_unreached() {
    let mut i = input(Path::Watcher);
    i.rungs_done = 3;
    assert_eq!(
        next_step(&i, 1_000 + 901),
        Step::Resolve {
            outcome: Ending::Unreached,
            cause: Cause::Exhausted
        }
    );
}

#[test]
fn after_the_third_rung_a_message_that_was_shown_resolves_unread() {
    let mut i = input(Path::Watcher);
    i.rungs_done = 3;
    i.state.shown = true;
    assert_eq!(
        next_step(&i, 1_000 + 901),
        Step::Resolve {
            outcome: Ending::Unread,
            cause: Cause::Exhausted
        }
    );
}

#[test]
fn a_message_the_recipient_has_but_not_read_gets_a_reworded_rung() {
    let mut i = input(Path::Watcher);
    i.state.shown = true;
    assert_eq!(
        next_step(&i, 1_000 + 120),
        Step::Rung {
            n: 1,
            path: Path::Watcher,
            reworded: true
        }
    );
}

#[test]
fn a_path_of_none_resolves_at_the_first_check_and_not_before() {
    let i = input(Path::None);
    assert_eq!(next_step(&i, 1_000 + 119), Step::Wait { until: 1_120 });
    assert_eq!(
        next_step(&i, 1_000 + 120),
        Step::Resolve {
            outcome: Ending::Unreached,
            cause: Cause::NoPath
        }
    );
}

#[test]
fn a_read_message_ends_the_tracking_at_once_whatever_the_age() {
    let mut i = input(Path::Watcher);
    i.state.read = true;
    for at in [0, 119, 120, 5_000] {
        assert_eq!(next_step(&i, 1_000 + at), Step::Close(Closed::Read));
    }
}

#[test]
fn a_closed_tracking_stays_closed_and_a_gone_recipient_is_not_retried() {
    let mut i = input(Path::Watcher);
    i.closed = true;
    assert_eq!(next_step(&i, 9_999), Step::Close(Closed::Already));
    let mut g = input(Path::Watcher);
    g.gone = true;
    assert_eq!(next_step(&g, 1_200), Step::Close(Closed::Gone));
}

#[test]
fn a_message_older_than_24_hours_is_never_retried() {
    let mut i = input(Path::Watcher);
    i.rungs_done = 3;
    assert!(matches!(
        next_step(&i, 1_000 + 86_399),
        Step::Resolve { .. }
    ));
    assert_eq!(next_step(&i, 1_000 + 86_400), Step::Close(Closed::Expired));
}

#[test]
fn a_parked_member_waits_for_its_return_and_then_resumes() {
    let mut i = input(Path::Watcher);
    i.parked_until = Some(5_000);
    assert_eq!(next_step(&i, 1_500), Step::Wait { until: 5_000 });
    assert!(matches!(
        next_step(&i, 5_000),
        Step::Rung { .. } | Step::Skip { .. }
    ));
}

#[test]
fn a_hook_path_cannot_wake_so_rung_one_is_skipped_and_the_next_two_print_a_line() {
    let mut i = input(Path::Hook);
    assert_eq!(
        next_step(&i, 1_120),
        Step::Skip {
            n: 1,
            reason: "no-wake"
        }
    );
    i.rungs_done = 1;
    assert!(matches!(
        next_step(&i, 1_360),
        Step::Rung {
            n: 2,
            path: Path::Hook,
            ..
        }
    ));
}

#[test]
fn an_open_wait_is_not_retried() {
    let i = input(Path::Wait);
    assert_eq!(
        next_step(&i, 1_120),
        Step::Skip {
            n: 1,
            reason: "waiting"
        }
    );
}

#[test]
fn a_check_that_comes_late_skips_the_rungs_it_missed_instead_of_firing_them_together() {
    let i = input(Path::Watcher);
    assert_eq!(
        next_step(&i, 1_000 + 400),
        Step::Skip {
            n: 1,
            reason: "late"
        }
    );
    let mut j = input(Path::Watcher);
    j.rungs_done = 1;
    assert!(matches!(
        next_step(&j, 1_000 + 400),
        Step::Rung { n: 2, .. }
    ));
}

#[test]
fn only_a_wait_the_hook_and_the_read_count_and_a_pointer_alone_does_not() {
    let c = |read, hook, wait, muted| Cursors {
        read,
        hook,
        wait,
        muted,
    };
    assert_eq!(fold(5, false, &c(0, 0, 0, false)), State::default());
    assert!(fold(5, false, &c(0, 0, 5, false)).delivered);
    assert!(fold(5, false, &c(0, 5, 0, false)).shown);
    assert!(fold(5, false, &c(5, 0, 0, false)).read);
    assert!(!fold(5, false, &c(4, 4, 4, false)).read);
}

#[test]
fn a_muted_room_shows_only_what_mentions_the_member() {
    let c = Cursors {
        read: 0,
        hook: 9,
        wait: 0,
        muted: true,
    };
    assert!(!fold(5, false, &c).shown);
    assert!(fold(5, true, &c).shown);
}

#[test]
fn the_sender_line_is_the_template_and_says_nothing_of_what_the_recipient_saw() {
    let dm = resolution_line(TrackKind::Dm, 12, "ann", Cause::NoPath);
    assert_eq!(
        dm,
        "your dm #12 to ann was not acted on after 3 tries over 15 minutes (ann has no way to be woken while idle). Try another member, or use klatch ask so the board carries it."
    );
    for kind in [
        TrackKind::Dm,
        TrackKind::Question,
        TrackKind::Reply,
        TrackKind::Mention,
    ] {
        for cause in [Cause::NoPath, Cause::Exhausted] {
            let line = resolution_line(kind, 3, "ann", cause);
            for word in line.split(|c: char| !c.is_alphanumeric()) {
                assert!(
                    !matches!(word, "shown" | "read" | "seen" | "delivered"),
                    "{line}"
                );
            }
        }
    }
}

#[test]
fn the_recipient_line_names_the_sender_the_number_and_the_age() {
    assert_eq!(
        still_unread_line("bob", 4, 360),
        "still unread: message #4 from bob, posted 6m ago"
    );
}

#[test]
fn a_path_word_round_trips() {
    for p in [
        Path::Hook,
        Path::Watcher,
        Path::Channel,
        Path::Wait,
        Path::None,
    ] {
        assert_eq!(Path::parse(p.word()), Some(p));
    }
    assert_eq!(Path::parse("bogus"), None);
}

#[test]
fn a_resolved_outcome_word_round_trips_its_cause_and_noun() {
    let w = resolved_outcome(Ending::Unreached, Cause::NoPath, TrackKind::Dm);
    assert_eq!(w, "resolved:unreached:no-path:dm");
    assert_eq!(parse_resolved(&w), Some((Cause::NoPath, TrackKind::Dm)));
    assert_eq!(parse_resolved("tried"), None);
    assert_eq!(parse_resolved("closed:read"), None);
}

#[test]
fn a_pair_takes_ten_open_trackings_and_refuses_the_eleventh() {
    assert_eq!(PAIR_OPEN_CAP, 10);
    assert!(!pair_full(0));
    assert!(!pair_full(9), "nine open: the tenth is still tracked");
    assert!(pair_full(10), "ten open: the eleventh is not");
    assert!(pair_full(11));
}

#[test]
fn a_capped_message_closes_with_its_own_word() {
    assert_eq!(Closed::Capped.word(), "capped");
}

#[test]
fn a_message_is_settled_by_the_recipients_word_or_its_senders_close_and_by_nothing_earlier() {
    let at = |seq: i64, sender: &str, body: &str| Message {
        seq,
        ..msg(sender, body)
    };
    // message 7 is a's
    let m = msg("a", "ping");
    for body in [
        "answer to #7: yes",
        "declined #7 busy:",
        "failed #7",
        "partial #7",
        "need-info #7",
    ] {
        assert!(settled(&m, "b", &[at(8, "b", body)]), "{body}");
        assert!(!settled(&m, "b", &[at(8, "c", body)]), "{body}");
        assert!(!settled(&m, "b", &[at(6, "b", body)]), "earlier: {body}");
    }
    assert!(settled(&m, "b", &[at(8, "a", "closed #7 ok")]));
    assert!(!settled(&m, "b", &[at(8, "b", "closed #7 ok")]));
    // a reply about the recipient's own ask #3 is settled when the recipient closes that ask
    let reply = msg("a", "answer to #3: done");
    assert!(settled(&reply, "b", &[at(8, "b", "closed #3")]));
    assert!(!settled(&reply, "b", &[at(8, "b", "closed #4")]));
}

#[test]
fn a_typed_name_does_not_close_for_a_verified_sender() {
    let mut m = msg("a", "ping");
    m.attribution = Attribution::Verified;
    let close = |attribution| Message {
        seq: 8,
        attribution,
        ..msg("a", "closed #7")
    };
    assert!(!settled(&m, "b", &[close(Attribution::Unattributed)]));
    assert!(settled(&m, "b", &[close(Attribution::Verified)]));
}

#[test]
fn every_settling_word_is_one_the_store_looks_for() {
    for prefix in SETTLING_PREFIXES {
        let body = format!("{prefix}7: x");
        assert!(
            helper_word_target(&body) == Some(7) || closed_target(&body) == Some(7),
            "{prefix}"
        );
    }
}

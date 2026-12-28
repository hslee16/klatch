use super::*;
use crate::gateway::DeliveryView;

#[test]
fn unread_messages_from_others_count_and_your_own_do_not() {
    let g = open();
    g.join(&alice(), "r").unwrap();
    g.set_delivery_view(&alice(), DeliveryView::All).unwrap();
    g.post(&alice(), "r", "mine").unwrap();
    assert_eq!(g.wakeable(&alice(), "r").unwrap(), 0);
    g.post(&bob(), "r", "one").unwrap();
    g.post(&bob(), "r", "two").unwrap();
    assert_eq!(g.wakeable(&alice(), "r").unwrap(), 2);
}

#[test]
fn counting_moves_no_cursor_so_the_messages_stay_unread() {
    let g = open();
    g.join(&alice(), "r").unwrap();
    g.post(&bob(), "r", "one").unwrap();
    g.wakeable(&alice(), "r").unwrap();
    assert_eq!(g.read(&alice(), "r", true).unwrap().len(), 1);
    assert_eq!(g.wakeable(&alice(), "r").unwrap(), 0);
}

#[test]
fn a_muted_room_counts_only_mentions() {
    let g = open();
    g.join(&alice(), "r").unwrap();
    g.set_muted(&alice(), "r", true).unwrap();
    g.post(&bob(), "r", "chatter").unwrap();
    assert_eq!(g.wakeable(&alice(), "r").unwrap(), 0);
    g.post(&bob(), "r", "@alice look").unwrap();
    assert_eq!(g.wakeable(&alice(), "r").unwrap(), 1);
}

#[test]
fn counting_goes_through_the_guard_and_checks_the_name() {
    let g = Gateway::new(
        SpyStore::new(),
        FixedClock(1),
        Rc::new(SpyGuard::denying(&["locked"])),
    );
    assert!(is_refused(g.wakeable(&alice(), "locked")));
    assert!(is_invalid(g.wakeable(&alice(), "bad room")));
}

#[test]
fn counting_refreshes_presence_so_a_waiting_session_is_not_taken_for_gone() {
    let (g, t) = timed();
    g.join(&alice(), "r").unwrap();
    t.set(t.get() + 590);
    g.wakeable(&alice(), "r").unwrap();
    t.set(t.get() + 590);
    let who = g.who(&alice(), "r").unwrap();
    let me = who.iter().find(|m| m.name == "alice").unwrap();
    assert_eq!(
        t.get() - me.last_seen,
        590,
        "last seen should be the count's time"
    );
}

/// #3180: of two watchers that counted the same mail, only the first mark claims it.
#[test]
fn only_the_first_wake_mark_of_the_same_mail_claims_it() {
    let g = open();
    g.join(&alice(), "r").unwrap();
    g.set_delivery_view(&alice(), DeliveryView::All).unwrap();
    g.post(&bob(), "r", "one").unwrap();
    assert!(g.wake_mark(&alice(), "r").unwrap());
    assert!(!g.wake_mark(&alice(), "r").unwrap());
    g.post(&bob(), "r", "two").unwrap();
    assert!(g.wake_mark(&alice(), "r").unwrap());
}

#[test]
fn a_wake_mark_stops_the_next_wake_but_not_a_wait_or_a_read() {
    let g = open();
    g.join(&alice(), "r").unwrap();
    g.set_delivery_view(&alice(), DeliveryView::All).unwrap();
    g.post(&bob(), "r", "one").unwrap();
    assert_eq!(g.wakeable(&alice(), "r").unwrap(), 1);
    g.wake_mark(&alice(), "r").unwrap();
    assert_eq!(g.wakeable(&alice(), "r").unwrap(), 0);
    assert_eq!(g.wait_poll(&alice(), "r").unwrap().len(), 1);
    g.post(&bob(), "r", "two").unwrap();
    assert_eq!(g.wakeable(&alice(), "r").unwrap(), 1);
    assert_eq!(g.read(&alice(), "r", false).unwrap().len(), 2);
}

#[test]
fn a_wake_summary_gives_the_count_and_the_newest_seq_and_zero_when_nothing_is_unread() {
    let g = open();
    g.join(&alice(), "r").unwrap();
    g.set_delivery_view(&alice(), DeliveryView::All).unwrap();
    assert_eq!(g.wake_summary(&alice(), "r").unwrap(), (0, 0));
    g.post(&bob(), "r", "one").unwrap();
    let last = g.post(&bob(), "r", "two").unwrap().seq;
    assert_eq!(g.wake_summary(&alice(), "r").unwrap(), (2, last));
}

// #2772: a wake costs the session a model turn, so by default only mail for the member wakes it. An explicit
// `view all` keeps the old behaviour, and the prompt hook (which is already a turn) still shows everything.
#[test]
fn by_default_only_mail_for_the_member_wakes_it() {
    let g = open();
    g.join(&alice(), "r").unwrap();
    g.post(&bob(), "r", "status chatter").unwrap();
    assert_eq!(
        g.wakeable(&alice(), "r").unwrap(),
        0,
        "chatter wakes no one"
    );
    g.post(&bob(), "r", "@alice look at this").unwrap();
    g.post(&bob(), "r", "@all the build is red").unwrap();
    assert_eq!(g.wakeable(&alice(), "r").unwrap(), 2);
    assert_eq!(
        g.read(&alice(), "r", true).unwrap().len(),
        3,
        "the chatter stays unread for the prompt hook"
    );
}

#[test]
fn a_direct_message_wakes_without_a_mention() {
    let g = open();
    g.join(&alice(), "lobby").unwrap();
    g.dm(&bob(), "alice", "have you a minute", None).unwrap();
    let room = crate::domain::dm_room("alice", "bob");
    assert_eq!(g.wakeable(&alice(), &room).unwrap(), 1);
}

#[test]
fn an_explicit_all_view_wakes_for_every_message() {
    let g = open();
    g.join(&alice(), "r").unwrap();
    g.set_delivery_view(&alice(), DeliveryView::All).unwrap();
    g.post(&bob(), "r", "status chatter").unwrap();
    assert_eq!(g.wakeable(&alice(), "r").unwrap(), 1);
    assert_eq!(g.delivery_view(&alice()).unwrap(), DeliveryView::All);
}

#[test]
fn a_scope_view_still_wakes_for_its_own_scope_and_mail() {
    let g = open();
    g.set_scope(&alice(), "git:a").unwrap();
    g.set_scope(&bob(), "git:a").unwrap();
    g.set_scope(&carol(), "git:b").unwrap();
    for p in [alice(), bob(), carol()] {
        g.join(&p, "r").unwrap();
    }
    g.set_delivery_view(&alice(), DeliveryView::Scope).unwrap();
    g.post(&bob(), "r", "same repository").unwrap();
    g.post(&carol(), "r", "other repository chatter").unwrap();
    assert_eq!(g.wakeable(&alice(), "r").unwrap(), 1);
}

fn carol() -> Principal {
    Principal::unattributed("carol")
}

#[test]
fn an_answer_to_the_members_own_ask_wakes_it_without_a_mention() {
    let g = open();
    g.join(&alice(), "r").unwrap();
    let seq = g
        .post(&alice(), "r", "seeking: interface: what does f return")
        .unwrap()
        .seq;
    g.post(&bob(), "r", "status chatter").unwrap();
    assert_eq!(g.wakeable(&alice(), "r").unwrap(), 0);
    g.post(&bob(), "r", &format!("answer to #{seq}: a string"))
        .unwrap();
    assert_eq!(g.wakeable(&alice(), "r").unwrap(), 1);
}

#[test]
fn a_decline_a_question_and_a_partial_on_the_members_own_ask_wake_it() {
    let g = open();
    g.join(&alice(), "r").unwrap();
    let seq = g.post(&alice(), "r", "seeking: review: PR #9").unwrap().seq;
    for (i, word) in [
        "declined #{} busy: later",
        "need-info #{}: which file",
        "partial #{}: half done",
    ]
    .iter()
    .enumerate()
    {
        g.post(&bob(), "r", &word.replace("{}", &seq.to_string()))
            .unwrap();
        assert_eq!(g.wakeable(&alice(), "r").unwrap(), i + 1, "{word}");
    }
}

#[test]
fn an_answer_to_someone_elses_ask_does_not_wake_the_member() {
    let g = open();
    g.join(&alice(), "r").unwrap();
    let seq = g
        .post(&bob(), "r", "seeking: interface: what does f return")
        .unwrap()
        .seq;
    g.post(&carol(), "r", &format!("answer to #{seq}: a string"))
        .unwrap();
    assert_eq!(g.wakeable(&alice(), "r").unwrap(), 0);
}

#[test]
fn resetting_a_chosen_view_returns_the_member_to_the_default() {
    let g = open();
    g.join(&alice(), "r").unwrap();
    assert_eq!(g.delivery_view(&alice()).unwrap(), DeliveryView::Default);
    g.set_delivery_view(&alice(), DeliveryView::All).unwrap();
    assert_eq!(g.delivery_view(&alice()).unwrap(), DeliveryView::All);
    g.post(&bob(), "r", "status chatter").unwrap();
    assert_eq!(
        g.wakeable(&alice(), "r").unwrap(),
        1,
        "all wakes for everything"
    );
    g.set_delivery_view(&alice(), DeliveryView::Default)
        .unwrap();
    assert_eq!(g.delivery_view(&alice()).unwrap(), DeliveryView::Default);
    assert_eq!(
        g.wakeable(&alice(), "r").unwrap(),
        0,
        "the default wakes only for mail"
    );
    g.set_delivery_view(&alice(), DeliveryView::Scope).unwrap();
    g.set_delivery_view(&alice(), DeliveryView::Default)
        .unwrap();
    assert_eq!(g.delivery_view(&alice()).unwrap(), DeliveryView::Default);
}

#[test]
fn the_wake_says_why_by_kind_without_any_text() {
    let g = open();
    g.join(&alice(), "r").unwrap();
    let ask = g
        .post(&alice(), "r", "seeking: interface: what does f return")
        .unwrap()
        .seq;
    g.post(&bob(), "r", "status chatter").unwrap();
    g.post(&bob(), "r", "@alice look at this").unwrap();
    g.post(&bob(), "r", "@all the build is red").unwrap();
    g.post(&bob(), "r", &format!("answer to #{ask}: a string"))
        .unwrap();
    let why = g.wake_why(&alice(), "r").unwrap();
    assert_eq!(why.mentions, 1);
    assert_eq!(why.broadcasts, 1);
    assert_eq!(why.on_own_ask, vec![ask]);
    assert!(why.routed.is_empty());
    assert_eq!(why.from, vec!["bob".to_string()], "each sender once");
    let phrase = why.phrase();
    assert!(
        !phrase.contains("chatter") && !phrase.contains("string"),
        "{phrase}"
    );
}

#[test]
fn a_member_that_chose_all_gets_no_reason_for_plain_chatter() {
    let g = open();
    g.join(&alice(), "r").unwrap();
    g.set_delivery_view(&alice(), DeliveryView::All).unwrap();
    g.post(&bob(), "r", "status chatter").unwrap();
    assert_eq!(g.wakeable(&alice(), "r").unwrap(), 1);
    let why = g.wake_why(&alice(), "r").unwrap();
    assert!(why.is_empty(), "no kind of mail for the member");
    assert_eq!(why.from, vec!["bob".to_string()], "but the sender is known");
}

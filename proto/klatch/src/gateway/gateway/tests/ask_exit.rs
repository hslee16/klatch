//! A member leaves an `ask-N` working room when its ask closes (#2973): the hook stops walking it, its history stays
//! readable, and nobody is dropped who still has something there.

use super::*;
use crate::store::SqliteStore;

type G = Gateway<SqliteStore>;

fn gateway() -> G {
    Gateway::new(
        SqliteStore::open_in_memory().unwrap(),
        FixedClock(100),
        AllowAll,
    )
}

fn carol() -> Principal {
    Principal::unattributed("carol")
}

/// alice asks in `lobby` (ask 1); alice and bob meet in `ask-1`.
fn asked() -> G {
    let g = gateway();
    for who in [alice(), bob()] {
        g.join(&who, "lobby").unwrap();
    }
    g.post(&alice(), "lobby", "seeking: a retry limit").unwrap();
    for who in [alice(), bob()] {
        g.join(&who, "ask-1").unwrap();
    }
    g.post(&bob(), "ask-1", "looking at it").unwrap();
    g
}

fn in_ask(g: &G, who: &Principal) -> bool {
    g.rooms(who).unwrap().iter().any(|r| r == "ask-1")
}

fn walked(g: &G, who: &Principal) -> Vec<String> {
    g.digest(who)
        .unwrap()
        .rooms
        .into_iter()
        .map(|r| r.room)
        .collect()
}

fn both_left(g: &G) -> bool {
    !in_ask(g, &alice()) && !in_ask(g, &bob())
}

#[test]
fn an_answer_takes_every_member_out_and_the_history_stays_readable() {
    let g = asked();
    g.post(&bob(), "lobby", "answer to #1: three").unwrap();
    assert!(both_left(&g));
    assert_eq!(walked(&g, &alice()), ["lobby"]);
    for who in [alice(), bob()] {
        let h = g.history(&who, "ask-1", Default::default()).unwrap();
        assert_eq!(h.messages.len(), 1, "history is as before");
        assert_eq!(
            g.read(&who, "ask-1", false).unwrap().len(),
            usize::from(who.member == "alice")
        );
    }
    assert!(both_left(&g), "reading it does not rejoin");
}

#[test]
fn every_way_of_closing_takes_the_members_out() {
    for word in ["closed #1", "closed #1 ok", "closed #1 unresolved"] {
        let g = asked();
        g.post(&alice(), "lobby", word).unwrap();
        assert!(both_left(&g), "{word}");
    }
    let g = asked();
    g.admin_close_ask(&admin(), "lobby", 1).unwrap();
    assert!(both_left(&g), "the human's close");
}

#[test]
fn what_does_not_close_the_ask_keeps_the_members() {
    for word in [
        "declined #1 busy: later",
        "declined #1 cannot: not mine",
        "failed #1: no luck",
        "partial #1: half",
        "need-info #1: which?",
        "closed #7",
    ] {
        let g = asked();
        g.post(&bob(), "lobby", word).unwrap();
        assert!(in_ask(&g, &alice()) && in_ask(&g, &bob()), "{word}");
    }
    let g = gateway();
    g.join(&alice(), "lobby").unwrap();
    g.post(&alice(), "lobby", "seeking: review: PR #1").unwrap();
    g.join(&alice(), "ask-1").unwrap();
    g.post(&alice(), "lobby", "closed #1").unwrap();
    assert!(in_ask(&g, &alice()), "a review ask stays open");
}

#[test]
fn a_reopen_brings_the_members_back() {
    let g = asked();
    g.post(&alice(), "lobby", "closed #1 unresolved").unwrap();
    g.post(&alice(), "lobby", "reopen #1: it fails").unwrap();
    assert!(in_ask(&g, &alice()) && in_ask(&g, &bob()));
    assert_eq!(walked(&g, &bob()), ["ask-1", "lobby"]);
}

#[test]
fn an_open_ask_with_the_same_number_elsewhere_keeps_the_room() {
    let g = asked();
    g.join(&carol(), "side").unwrap();
    g.post(&carol(), "side", "seeking: something else").unwrap();
    g.post(&alice(), "lobby", "closed #1 ok").unwrap();
    assert!(in_ask(&g, &bob()), "ask-1 is also the room of side's #1");
    g.post(&carol(), "side", "closed #1 ok").unwrap();
    assert!(both_left(&g));
}

#[test]
fn unread_directed_mail_keeps_the_member_until_the_hook_has_shown_it() {
    let g = asked();
    g.post(&alice(), "ask-1", "@bob the file is a.rs").unwrap();
    g.post(&alice(), "lobby", "closed #1 ok").unwrap();
    assert!(in_ask(&g, &bob()));
    let d = g.digest(&bob()).unwrap();
    let room = d.rooms.iter().find(|r| r.room == "ask-1").unwrap();
    assert!(room.messages.iter().any(|m| m.body.starts_with("@bob")));
    g.digest(&bob()).unwrap();
    assert!(!in_ask(&g, &bob()), "shown, so bob leaves");
}

#[test]
fn a_live_claim_keeps_the_member_until_it_is_released() {
    let g = asked();
    g.claim(
        &bob(),
        "ask-1",
        &ClaimSpec::new("src/a.rs", 1000, "editing"),
    )
    .unwrap();
    g.post(&alice(), "lobby", "closed #1 ok").unwrap();
    g.digest(&bob()).unwrap();
    assert!(in_ask(&g, &bob()) && !in_ask(&g, &alice()));
    g.release(&bob(), "ask-1", "src/a.rs").unwrap();
    g.digest(&bob()).unwrap();
    assert!(!in_ask(&g, &bob()));
}

#[test]
fn an_open_ask_or_question_in_the_working_room_keeps_its_members() {
    for word in ["seeking: a second opinion", "question: which file?"] {
        let g = asked();
        g.post(&bob(), "ask-1", word).unwrap();
        g.post(&alice(), "lobby", "closed #1 ok").unwrap();
        assert!(in_ask(&g, &bob()) && in_ask(&g, &alice()), "{word}");
    }
}

#[test]
fn joining_posting_or_claiming_again_brings_a_member_back() {
    for again in ["join", "post", "claim"] {
        let g = asked();
        g.post(&alice(), "lobby", "closed #1 ok").unwrap();
        match again {
            "join" => g.join(&bob(), "ask-1").unwrap(),
            "post" => drop(g.post(&bob(), "ask-1", "one more thing").unwrap()),
            _ => drop(
                g.claim(&bob(), "ask-1", &ClaimSpec::new("src/a.rs", 1000, "x"))
                    .unwrap(),
            ),
        }
        assert!(in_ask(&g, &bob()) && !in_ask(&g, &alice()), "{again}");
    }
}

#[test]
fn mail_directed_at_a_member_that_left_is_shown_and_then_it_leaves_again() {
    for word in ["@alice see the last line", "@all heads up"] {
        let g = asked();
        g.post(&alice(), "lobby", "closed #1 ok").unwrap();
        g.post(&bob(), "ask-1", word).unwrap();
        assert!(in_ask(&g, &alice()), "{word}");
        assert!(walked(&g, &alice()).contains(&"ask-1".to_string()));
        g.digest(&alice()).unwrap();
        assert!(!in_ask(&g, &alice()), "{word}: shown");
    }
}

/// The statements of one digest of alice after `n` asks with a working room, all closed.
fn statements_after(n: usize) -> u64 {
    let g = gateway();
    for who in [alice(), bob()] {
        g.join(&who, "lobby").unwrap();
    }
    for i in 0..n {
        let ask = format!("seeking: help with part {i}");
        let seq = g.post(&alice(), "lobby", &ask).unwrap().seq;
        let room = format!("ask-{seq}");
        g.join(&alice(), &room).unwrap();
        g.post(&bob(), "lobby", &format!("answer to #{seq}: done"))
            .unwrap();
    }
    g.digest(&alice()).unwrap();
    g.digest(&alice()).unwrap();
    let before = g.store.selects_made();
    g.digest(&alice()).unwrap();
    g.store.selects_made() - before
}

#[test]
fn a_hook_makes_no_more_statements_for_more_closed_ask_rooms() {
    assert_eq!(statements_after(1), statements_after(30));
}

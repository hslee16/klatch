//! The policy and store reads of one command do not grow with rooms x members x messages (#2973). A room's policy
//! (chain, label, direct-message record) is read once for a whole pass over its members or messages; what is about
//! one member (stop, clearance, grant, role) is still read for each, and nothing read is kept for the next command.

use super::*;
use crate::domain::Principal;

fn world() -> (Gateway<SpyStore>, std::rc::Rc<std::cell::Cell<i64>>) {
    let (g, t) = timed();
    let rooms = ["a", "b", "c", "d", "lobby"];
    for i in 0..100 {
        let who = Principal::unattributed(&format!("m{i}"));
        g.join(&who, rooms[i % 4]).unwrap();
        g.join(&who, "lobby").unwrap();
    }
    g.retry_due().unwrap();
    for i in 0..300 {
        let who = Principal::unattributed(&format!("m{}", i % 100));
        t.set(t.get() + 1);
        g.post(
            &who,
            rooms[(i % 100) % 4],
            &format!("hello @m{}", (i + 4) % 100),
        )
        .unwrap();
    }
    t.set(t.get() + 300);
    (g, t)
}

/// How many times the policy rows whose key starts with `prefix` were read since the last reset.
fn reads(g: &Gateway<SpyStore>, prefix: &str) -> usize {
    let log = g.store.policy_reads.borrow();
    log.iter().filter(|k| k.starts_with(prefix)).count()
}

fn reset(g: &Gateway<SpyStore>) {
    g.store.policy_reads.borrow_mut().clear();
}

fn ask(g: &Gateway<SpyStore>, body: &str) -> i64 {
    let who = Principal::unattributed("m2");
    g.post(&who, "lobby", body).unwrap().seq
}

#[test]
fn routing_an_ask_reads_the_rooms_policy_once_and_each_members_own_policy_still() {
    let (g, _) = world();
    reset(&g);
    let seq = ask(&g, "seeking: a limit");
    // the post itself checks the room a few times before the routing pass
    assert!(reads(&g, "chain") <= 8, "chain {}", reads(&g, "chain"));
    assert!(reads(&g, "label:") <= 4, "label {}", reads(&g, "label:"));
    assert!(reads(&g, "dm:") <= 5, "dm {}", reads(&g, "dm:"));
    for own in ["trip:member:", "clearance:", "role:"] {
        assert!(reads(&g, own) >= 99, "{own} {}", reads(&g, own));
    }
    let routes = g.store.ask_routes("lobby").unwrap();
    assert!(routes.iter().any(|r| r.seq == seq), "the ask is routed");
}

#[test]
fn a_relabel_between_two_commands_is_seen_by_the_second() {
    let (g, _) = world();
    ask(&g, "seeking: a limit");
    g.store
        .policy_set("label:lobby", Some("private"), 100)
        .unwrap();
    // the asker may post there, nobody else may read it
    g.store
        .policy_set("clearance:m2", Some("private"), 100)
        .unwrap();
    let seq = ask(&g, "seeking: another limit");
    let routes = g.store.ask_routes("lobby").unwrap();
    assert!(
        routes.iter().all(|r| r.seq != seq),
        "no member is cleared for the relabelled room: {routes:?}"
    );
}

#[test]
fn a_retry_run_reads_each_rooms_records_once_and_looks_up_only_the_recipients() {
    let (g, t) = world();
    t.set(t.get() + 20);
    reset(&g);
    let calls = g.store.calls.get();
    let steps = g.retry_due().unwrap();
    assert!(reads(&g, "dm:") <= 5, "dm {}", reads(&g, "dm:"));
    let made = g.store.calls.get() - calls;
    // 200 messages with one recipient each, in rooms of 25
    assert!(made < 1_500, "{made} store calls in {steps} steps");
}

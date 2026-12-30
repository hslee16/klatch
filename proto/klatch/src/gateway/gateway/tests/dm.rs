use super::*;

#[test]
fn a_direct_message_goes_to_a_room_both_members_are_in() {
    let g = open();
    let (room, _) = g.dm(&alice(), "bob", "hello bob", None).unwrap();
    assert_eq!(room, "dm.alice.bob");
    let got = g.read(&bob(), &room, false).unwrap();
    assert_eq!(got[0].body, "hello bob");
    let d = g.digest(&bob()).unwrap();
    assert_eq!(d.rooms[0].room, room, "the recipient's digest shows it");
    assert_eq!(g.dm(&bob(), "alice", "hi", None).unwrap().0, room);
}

#[test]
fn the_label_of_a_direct_message_room_is_the_lower_clearance_of_the_two() {
    let g = open();
    g.admin_set_clearance(&admin(), "alice", "private").unwrap();
    g.admin_set_clearance(&admin(), "bob", "internal").unwrap();
    let (room, _) = g.dm(&alice(), "bob", "x", None).unwrap();
    assert_eq!(g.room_label(&room).unwrap(), "internal");
    assert_eq!(
        g.tail(&alice(), &room, (0, 5)).unwrap()[0].label,
        "internal"
    );
}

#[test]
fn a_message_above_the_ceiling_is_refused_and_a_lower_label_is_allowed() {
    let g = open();
    g.admin_set_clearance(&admin(), "alice", "private").unwrap();
    g.admin_set_clearance(&admin(), "bob", "internal").unwrap();
    let err = g
        .dm(&alice(), "bob", "a private fact", Some("private"))
        .unwrap_err();
    assert_eq!(rule_of(err), "label");
    let (room, _) = g.dm(&alice(), "bob", "less so", Some("public")).unwrap();
    assert_eq!(g.tail(&alice(), &room, (0, 5)).unwrap()[0].label, "public");
}

#[test]
fn the_ceiling_follows_a_change_of_clearance() {
    let g = open();
    g.admin_set_clearance(&admin(), "alice", "private").unwrap();
    g.admin_set_clearance(&admin(), "bob", "private").unwrap();
    let (room, _) = g.dm(&alice(), "bob", "x", None).unwrap();
    assert_eq!(g.room_label(&room).unwrap(), "private");
    g.admin_set_clearance(&admin(), "bob", "public").unwrap();
    assert_eq!(g.room_label(&room).unwrap(), "public");
    assert_eq!(
        rule_of(g.dm(&alice(), "bob", "y", Some("private")).unwrap_err()),
        "label"
    );
}

#[test]
fn nobody_else_can_use_the_room() {
    let g = open();
    let (room, _) = g.dm(&alice(), "bob", "x", None).unwrap();
    let carol = Principal::unattributed("carol");
    for (name, err) in [
        ("join", g.join(&carol, &room).err()),
        ("read", g.read(&carol, &room, false).err()),
        ("post", g.post(&carol, &room, "hi").err()),
        ("who", g.who(&carol, &room).err()),
    ] {
        assert_eq!(
            rule_of(err.unwrap_or_else(|| panic!("{name} allowed"))),
            "dm-members",
            "{name}"
        );
    }
    assert_eq!(g.who(&alice(), &room).unwrap().len(), 2);
}

#[test]
fn a_dm_room_name_nobody_made_is_reserved() {
    let g = open();
    assert_eq!(
        rule_of(g.join(&alice(), "dm.alice.bob").unwrap_err()),
        "dm-reserved"
    );
    assert_eq!(
        rule_of(g.post(&alice(), "dm.x.y", "hi").unwrap_err()),
        "dm-reserved"
    );
}

#[test]
fn a_direct_message_to_oneself_or_a_bad_name_is_invalid() {
    let g = open();
    assert!(is_invalid(g.dm(&alice(), "alice", "x", None)));
    assert!(is_invalid(g.dm(&alice(), "bad name", "x", None)));
    assert!(is_invalid(g.dm(&alice(), "bob", "  ", None)));
}

#[test]
fn a_direct_message_passes_the_same_checks_as_a_post() {
    let g = open();
    assert_eq!(
        rule_of(
            g.dm(&alice(), "bob", "key AKIAIOSFODNN7EXAMPLE", None)
                .unwrap_err()
        ),
        "credentials"
    );
    g.admin_pause(&admin(), true).unwrap();
    assert_eq!(
        rule_of(g.dm(&alice(), "bob", "x", None).unwrap_err()),
        "admin-pause"
    );
}

#[test]
fn a_blocked_recipient_is_not_pulled_into_the_room() {
    let g = open();
    g.admin_remove_member(&admin(), "*", "bob").unwrap();
    let (room, _) = g.dm(&alice(), "bob", "x", None).unwrap();
    assert_eq!(
        rule_of(g.read(&bob(), &room, false).unwrap_err()),
        "admin-block"
    );
}

/// #1196: every member-reachable reader of a room refuses a third member of a direct message with `dm-members`.
#[test]
fn a_third_member_reads_a_dm_through_no_reader() {
    let g = open();
    let (room, _) = g.dm(&alice(), "bob", "the secret", None).unwrap();
    // a fresh third member for each reader, so one refusal never trips the breaker for the next
    let c = |n: &str| Principal::unattributed(n);
    let mut sub = crate::gateway::Subscription::new(&room, 0, 10);
    let results: Vec<(&str, Option<crate::domain::Error>)> = vec![
        ("tail", g.tail(&c("c1"), &room, (0, 10)).err()),
        ("tail_scan", g.tail_scan(&c("c2"), &room, (0, 10)).err()),
        ("head", g.head(&c("c3"), &room).err()),
        ("read", g.read(&c("c4"), &room, false).err()),
        ("wait_poll", g.wait_poll(&c("c5"), &room).err()),
        ("wait_seen", g.wait_seen(&c("c6"), &room, 1).err()),
        (
            "history",
            g.history(&c("c7"), &room, crate::gateway::HistoryRange::default())
                .err(),
        ),
        ("open_asks", g.open_asks(&c("c8"), &room).err()),
        ("stuck", g.stuck(&c("c9"), &room).err()),
        ("board", g.board(&c("c10"), &room).err()),
        ("receipt", g.receipt(&c("c11"), &room, 1).err()),
        ("subscription", sub.poll(&g, &c("c12"), 10).err()),
        (
            "request_crossing",
            g.request_crossing(&c("c13"), &room, 1, "town").err(),
        ),
        // not a reader, but it writes a member row in the room (#2341)
        ("ack", g.ack(&c("c14"), &room, 0).err()),
    ];
    for (name, err) in results {
        assert_eq!(
            rule_of(err.unwrap_or_else(|| panic!("{name} allowed a third member"))),
            "dm-members",
            "{name}"
        );
    }
    assert_eq!(g.who(&alice(), &room).unwrap().len(), 2, "no third seat");
    assert_eq!(
        rule_of(g.ack(&alice(), "dm.x.y", 0).unwrap_err()),
        "dm-reserved"
    );
}

#[test]
fn the_two_members_still_tail_their_dm_and_a_plain_room_is_unchanged() {
    let g = open();
    let (room, _) = g.dm(&alice(), "bob", "hello", None).unwrap();
    assert_eq!(g.tail(&alice(), &room, (0, 10)).unwrap().len(), 1);
    assert_eq!(g.tail(&bob(), &room, (0, 10)).unwrap().len(), 1);
    let carol = Principal::unattributed("carol");
    g.join(&alice(), "town").unwrap();
    g.post(&alice(), "town", "hi").unwrap();
    assert_eq!(g.tail(&carol, "town", (0, 10)).unwrap().len(), 1);
}

#[test]
fn the_admin_path_reads_a_dm_and_a_member_does_not_have_it() {
    let g = open();
    let (room, _) = g.dm(&alice(), "bob", "hello", None).unwrap();
    // the human's floor act (export) reads any room through its own named path
    assert_eq!(
        g.admin_tail_scan(&admin(), &room, (0, 10)).unwrap().0.len(),
        1
    );
    // on a members' gateway the admin path is an admin act: a plain member is refused it, a dm or not
    let m = open().for_members();
    let (room, _) = m.dm(&alice(), "bob", "hello", None).unwrap();
    let carol = Principal::unattributed("carol");
    assert_eq!(
        rule_of(m.admin_tail_scan(&carol, &room, (0, 10)).unwrap_err()),
        "admin-scope"
    );
}

#[test]
fn first_post_unread_counts_only_what_the_caller_may_read_and_a_refused_caller_learns_nothing() {
    let g = open();
    g.admin_set_room_label(&admin(), "vault", "private")
        .unwrap();
    g.admin_set_clearance(&admin(), "alice", "private").unwrap();
    g.post(&alice(), "vault", "the private fact").unwrap();
    // bob has no clearance: the guard refuses him before any count, and the refusal never repeats the text
    let err = g.first_post_unread(&bob(), "vault").unwrap_err();
    assert_eq!(rule_of(err), "clearance");
    let (room, _) = g.dm(&alice(), "bob", "hello bob", None).unwrap();
    // bob's first post in the thread: one message waits, counted, and nothing of it is returned
    g.post(&bob(), &room, "hi").unwrap();
    assert_eq!(g.first_post_unread(&bob(), &room).unwrap(), 1);
    // a second post is never a first
    g.post(&bob(), &room, "again").unwrap();
    assert_eq!(g.first_post_unread(&bob(), &room).unwrap(), 0);
}

#[test]
fn first_post_unread_loads_no_unread_list_for_a_member_that_already_posted_twice() {
    let g = open();
    g.post(&alice(), "r", "waiting").unwrap();
    g.post(&bob(), "r", "one").unwrap();
    g.post(&bob(), "r", "two").unwrap();
    let before = g.store.reads.get();
    assert_eq!(g.first_post_unread(&bob(), "r").unwrap(), 0);
    assert_eq!(
        g.store.reads.get(),
        before,
        "the cheap checks end it before the scan"
    );
    // a first post does load it, once
    g.post(&alice(), "q", "waiting").unwrap();
    g.post(&bob(), "q", "one").unwrap();
    let before = g.store.reads.get();
    assert_eq!(g.first_post_unread(&bob(), "q").unwrap(), 1);
    assert_eq!(g.store.reads.get(), before + 1);
}

#[test]
fn first_post_unread_is_zero_when_a_hook_digest_showed_the_room_though_messages_wait() {
    let g = open();
    g.post(&alice(), "r", "waiting").unwrap();
    g.post(&bob(), "r", "one").unwrap();
    g.digest(&bob()).unwrap();
    assert!(!g.read(&bob(), "r", false).unwrap().is_empty());
    assert_eq!(g.first_post_unread(&bob(), "r").unwrap(), 0);
}

// ---- #2349: two pairs can make one room name, so the record, not the name, says who a dm is between ----

#[test]
fn pairs_that_joined_alike_before_the_hash_each_get_their_own_room() {
    let g = open();
    // `b.c.b` with `c.b`, and `b.c.b` with `b.c`, both made `dm.b.c.b.c.b` before the hashed name
    let (me, first, second) = (Principal::unattributed("b.c.b"), "c.b", "b.c");
    let (room1, _) = g.dm(&me, first, "for the first", None).unwrap();
    let (room2, _) = g.dm(&me, second, "for the second", None).unwrap();
    assert_ne!(room1, room2);
    let first = Principal::unattributed(first);
    let got = g.read(&first, &room1, false).unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].body, "for the first");
    assert_eq!(
        rule_of(g.read(&first, &room2, false).unwrap_err()),
        "dm-members"
    );
}

#[test]
fn a_room_recorded_for_another_pair_still_refuses_a_dm() {
    let g = open();
    // a forged or colliding record on the very name this pair maps to
    let room = crate::domain::dm_room("a", "b.c");
    g.store
        .policy_set(&format!("dm:{room}"), Some("x,y"), 1)
        .unwrap();
    let a = Principal::unattributed("a");
    assert_eq!(
        rule_of(g.dm(&a, "b.c", "y", None).unwrap_err()),
        "dm-members"
    );
    assert_eq!(
        g.store.refusal_rules_since("a", 0).unwrap(),
        [("dm-members".to_string(), "dm".to_string())]
    );
    assert_eq!(
        g.store
            .policy_get(&format!("dm:{room}"))
            .unwrap()
            .as_deref(),
        Some("x,y")
    );
}

#[test]
fn the_look_for_a_pair_record_and_its_write_are_one_transaction() {
    use crate::store::{SqliteStore, insecure_test_key};
    use std::time::Duration;

    let dir = crate::store::test_dir::temp_db("dm-pair-atomic");
    let key = insecure_test_key();
    let open_at =
        |ms| SqliteStore::open_with_timeout(&dir, &key, Duration::from_millis(ms)).unwrap();
    let g = Gateway::new(SpyStore::over(open_at(5000)), FixedClock(100), AllowAll);

    // a colliding pair writes its record between this pair's look and its write
    let rival = open_at(100);
    let rival_result = Rc::new(std::cell::RefCell::new(None));
    let seen = rival_result.clone();
    let pair_key = format!("dm:{}", crate::domain::dm_room("a.b", "c"));
    *g.store.before_policy_set.borrow_mut() = Some(Box::new(move |k| {
        if k == pair_key {
            *seen.borrow_mut() = Some(rival.policy_set(k, Some("a,b.c"), 1));
        }
    }));

    g.dm(&Principal::unattributed("a.b"), "c", "x", None)
        .unwrap();

    let outcome = rival_result.borrow_mut().take();
    assert!(
        matches!(outcome, Some(Err(_))),
        "another process wrote the record between the look and the write: {outcome:?}"
    );
}

// ---- #2342: a refused dm leaves no pair record behind ----

fn pair_record(g: &Gateway<SpyStore>, room: &str) -> Option<String> {
    g.store.policy_get(&format!("dm:{room}")).unwrap()
}

#[test]
fn a_refused_dm_leaves_no_pair_record() {
    let g = open();
    let room = crate::domain::dm_room("alice", "bob");
    let refused = g
        .dm(&alice(), "bob", "key AKIAIOSFODNN7EXAMPLE", None)
        .unwrap_err();
    assert_eq!(rule_of(refused), "credentials");
    assert_eq!(pair_record(&g, &room), None, "refused text");
    g.admin_set_clearance(&admin(), "alice", "private").unwrap();
    g.admin_set_clearance(&admin(), "bob", "internal").unwrap();
    let refused = g.dm(&alice(), "bob", "x", Some("private")).unwrap_err();
    assert_eq!(rule_of(refused), "label");
    assert_eq!(pair_record(&g, &room), None, "label above the ceiling");
    g.admin_pause(&admin(), true).unwrap();
    let refused = g.dm(&alice(), "bob", "x", None).unwrap_err();
    assert_eq!(rule_of(refused), "admin-pause");
    assert_eq!(pair_record(&g, &room), None, "paused gateway");
    assert_eq!(
        pair_record(&g, &crate::domain::dm_room("alice", "x1")),
        None
    );
    g.admin_pause(&admin(), false).unwrap();
    // the refusals are kept as refusals, and an allowed dm still works afterwards
    let (made, _) = g.dm(&alice(), "bob", "fine", None).unwrap();
    assert_eq!(made, room);
    assert_eq!(pair_record(&g, &room).as_deref(), Some("alice,bob"));
}

#[test]
fn a_refused_first_dm_keeps_the_record_of_an_existing_pair() {
    let g = open();
    let (room, _) = g.dm(&alice(), "bob", "first", None).unwrap();
    let refused = g
        .dm(&alice(), "bob", "key AKIAIOSFODNN7EXAMPLE", None)
        .unwrap_err();
    assert_eq!(rule_of(refused), "credentials");
    assert_eq!(pair_record(&g, &room).as_deref(), Some("alice,bob"));
}

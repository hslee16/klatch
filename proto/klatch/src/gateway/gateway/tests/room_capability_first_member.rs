//! #2339: only a join, a post or another guarded creation may make a room. A read, a wait or an acknowledgement of a
//! name that has no message and no member writes no member row, so it cannot turn a later `post` into the use of a
//! room that already exists and skip the room-creation capability, the `create-room` audit row and the grantor. An act
//! that stores a member's own words about a room (status, mute) is a creation there, with the same check and record.

use super::*;
use crate::store::{PolicyStore, Shown};

/// Rooms are granted only, and `bob` holds no grant.
fn granted() -> Gateway<SpyStore> {
    let g = open();
    g.admin_set_room_creation_granted(&admin(), true).unwrap();
    g.admin_grant_room_capability(&admin(), "alice", true)
        .unwrap();
    g
}

type Act = fn(&Gateway<SpyStore>) -> Result<()>;

/// Every call that only looks at a room or moves the caller's own position in it.
const LOOKS: &[(&str, Act)] = &[
    ("read", |g| g.read(&bob(), "fresh", true).map(drop)),
    ("peek", |g| g.read(&bob(), "fresh", false).map(drop)),
    ("read_ranked", |g| g.read_ranked(&bob(), "fresh").map(drop)),
    ("read_through", |g| {
        g.read_through(&bob(), "fresh", 5).map(drop)
    }),
    ("first_post_unread", |g| {
        g.first_post_unread(&bob(), "fresh").map(drop)
    }),
    ("mark_shown read", |g| {
        g.mark_shown(&bob(), "fresh", Shown::Read, &[1])
    }),
    ("mark_shown wait", |g| {
        g.mark_shown(&bob(), "fresh", Shown::Wait, &[])
    }),
    ("wait_poll", |g| g.wait_poll(&bob(), "fresh").map(drop)),
    ("wait_seen", |g| g.wait_seen(&bob(), "fresh", 3)),
    ("wake_summary", |g| {
        g.wake_summary(&bob(), "fresh").map(drop)
    }),
    ("wakeable", |g| g.wakeable(&bob(), "fresh").map(drop)),
    ("wake_mark", |g| g.wake_mark(&bob(), "fresh").map(drop)),
    ("outside_view", |g| {
        g.outside_view(&bob(), "fresh").map(drop)
    }),
    ("ack", |g| g.ack(&bob(), "fresh", 7)),
];

fn creations(g: &Gateway<SpyStore>) -> usize {
    g.admin_audit(&admin(), 50)
        .unwrap()
        .iter()
        .filter(|a| a.action == "create-room")
        .count()
}

#[test]
fn looking_at_a_room_that_was_never_made_makes_no_member() {
    for (name, act) in LOOKS {
        let g = granted();
        act(&g).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(g.who(&alice(), "fresh").unwrap().is_empty(), "{name}");
        assert!(g.rooms(&bob()).unwrap().is_empty(), "{name}");
    }
}

#[test]
fn looking_first_does_not_let_a_member_without_the_capability_post() {
    for (name, act) in LOOKS {
        let g = granted();
        act(&g).unwrap_or_else(|e| panic!("{name}: {e}"));
        let posted = g.post(&bob(), "fresh", "hi");
        assert!(posted.is_err(), "{name}: the post made the room");
        assert_eq!(rule_of(posted.unwrap_err()), "room-capability", "{name}");
        assert_eq!(
            rule_of(g.join(&bob(), "fresh").unwrap_err()),
            "room-capability",
            "{name}"
        );
        assert_eq!(g.head(&alice(), "fresh").unwrap(), 0, "{name}");
        assert_eq!(creations(&g), 0, "{name}");
    }
}

#[test]
fn a_room_looked_at_first_is_still_audited_and_given_its_grantor_when_made() {
    for (name, act) in LOOKS {
        let g = open();
        // a grant left over from an earlier room of this name
        g.store
            .policy_set("room-clear:fresh:carol", Some("private"), 1)
            .unwrap();
        act(&g).unwrap_or_else(|e| panic!("{name}: {e}"));
        g.post(&alice(), "fresh", "hi").unwrap();
        assert_eq!(creations(&g), 1, "{name}");
        assert_eq!(
            g.room_grantor("fresh").unwrap().as_deref(),
            Some("alice"),
            "{name}"
        );
        assert_eq!(
            g.store.policy_get("room-clear:fresh:carol").unwrap(),
            None,
            "{name}"
        );
    }
}

#[test]
fn looking_at_a_room_that_exists_still_records_presence() {
    let g = granted();
    g.post(&alice(), "made", "hi").unwrap();
    assert_eq!(g.read(&bob(), "made", true).unwrap().len(), 1);
    assert!(g.rooms(&bob()).unwrap().contains(&"made".to_string()));
    g.post(&bob(), "made", "hello").unwrap();
}

#[test]
fn a_wait_that_started_before_the_room_was_made_sees_the_first_message() {
    let g = granted();
    assert!(g.wait_poll(&bob(), "later").unwrap().is_empty());
    assert_eq!(g.wake_summary(&bob(), "later").unwrap(), (0, 0));
    g.post(&alice(), "later", "hi @bob").unwrap();
    assert_eq!(g.wait_poll(&bob(), "later").unwrap().len(), 1);
    assert_eq!(g.wake_summary(&bob(), "later").unwrap().0, 1);
}

const WRITES: &[(&str, Act)] = &[
    ("status", |g| g.set_status(&bob(), "fresh", "busy")),
    ("mute", |g| g.set_muted(&bob(), "fresh", true)),
];

#[test]
fn a_status_or_mute_cannot_make_a_room_without_the_capability() {
    for (name, act) in WRITES {
        let g = granted();
        let did = act(&g);
        assert!(did.is_err(), "{name} made the room");
        assert_eq!(rule_of(did.unwrap_err()), "room-capability", "{name}");
        assert!(g.who(&alice(), "fresh").unwrap().is_empty(), "{name}");
        assert_eq!(
            rule_of(g.post(&bob(), "fresh", "hi").unwrap_err()),
            "room-capability",
            "{name}"
        );
    }
}

#[test]
fn a_status_or_mute_that_makes_a_room_is_audited_as_its_creation() {
    for (name, act) in WRITES {
        let g = open();
        act(&g).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(creations(&g), 1, "{name}");
        assert_eq!(
            g.room_grantor("fresh").unwrap().as_deref(),
            Some("bob"),
            "{name}"
        );
        // and only once: the room exists now
        act(&g).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(creations(&g), 1, "{name}");
    }
}

#[test]
fn a_status_or_mute_in_a_room_that_exists_needs_no_capability() {
    let g = granted();
    g.post(&alice(), "made", "hi").unwrap();
    g.set_status(&bob(), "made", "busy").unwrap();
    g.set_muted(&bob(), "made", true).unwrap();
}

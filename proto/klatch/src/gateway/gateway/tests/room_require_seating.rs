//! #2427: a room's harness requirement in `refuse` mode is judged by `join`, so no other call may put a member on the
//! room's list. A post, a read, a wait, an acknowledgement, a status or a mute from a member that is not seated there is
//! refused (rule `harness-capability`, recorded) and writes nothing. A member that is already seated keeps acting, and a
//! look that writes no member row is not refused.

use super::*;
use crate::gateway::Handoff;
use crate::harness::{ClaudeCode, Support};
use crate::store::{PolicyStore, Shown};

const SPEC: &str = "refuse:pre-action-enforcement";

fn claude() -> ClaudeCode {
    ClaudeCode::new(Support::Unknown(String::new()))
}

/// A room `r` that requires what only Claude Code has, with `alice` seated by it and one message.
fn gated() -> Gateway<SpyStore> {
    let g = open();
    g.admin_set_room_require(&admin(), "r", Some(SPEC)).unwrap();
    g.join_with_harness(&alice(), "r", &claude()).unwrap();
    g.post(&alice(), "r", "one").unwrap();
    g
}

type Act = fn(&Gateway<SpyStore>) -> Result<()>;

/// Every call that would write a member row for `bob` in `r`, with the operation its refusal is recorded under.
const SEATS: &[(&str, &str, Act)] = &[
    ("post", "post", |g| g.post(&bob(), "r", "hi").map(drop)),
    ("post_handoff", "post", |g| {
        let h = Handoff {
            kind: "note",
            payload: None,
        };
        g.post_handoff(&bob(), ("r", "hi", None), &h).map(drop)
    }),
    ("post_scoped", "post", |g| {
        g.post_scoped(&bob(), ("r", "seeking: x", None), "repo")
            .map(drop)
    }),
    ("read", "read", |g| g.read(&bob(), "r", true).map(drop)),
    ("peek", "read", |g| g.read(&bob(), "r", false).map(drop)),
    ("read_ranked", "read", |g| {
        g.read_ranked(&bob(), "r").map(drop)
    }),
    ("read_through", "read", |g| {
        g.read_through(&bob(), "r", 5).map(drop)
    }),
    ("mark_shown read", "read", |g| {
        g.mark_shown(&bob(), "r", Shown::Read, &[1])
    }),
    ("mark_shown wait", "read", |g| {
        g.mark_shown(&bob(), "r", Shown::Wait, &[1])
    }),
    ("wait_poll", "read", |g| g.wait_poll(&bob(), "r").map(drop)),
    ("wait_seen", "read", |g| g.wait_seen(&bob(), "r", 1)),
    ("wake_summary", "read", |g| {
        g.wake_summary(&bob(), "r").map(drop)
    }),
    ("wake_mark", "read", |g| g.wake_mark(&bob(), "r").map(drop)),
    ("outside_view", "read", |g| {
        g.outside_view(&bob(), "r").map(drop)
    }),
    ("ack", "ack", |g| g.ack(&bob(), "r", 1)),
    ("set_status", "status", |g| {
        g.set_status(&bob(), "r", "here")
    }),
    ("set_muted", "mute", |g| g.set_muted(&bob(), "r", true)),
];

fn seated(g: &Gateway<SpyStore>, name: &str) -> bool {
    g.who(&alice(), "r").unwrap().iter().any(|m| m.name == name)
}

#[test]
fn a_member_that_never_joined_cannot_be_seated_by_any_other_call() {
    for (name, operation, act) in SEATS {
        let g = gated();
        let e = match act(&g) {
            Ok(()) => panic!("{name}: admitted without the capability"),
            Err(e) => e,
        };
        assert_eq!(rule_of(e), "harness-capability", "{name}");
        assert!(!seated(&g, "bob"), "{name}: seated");
        assert_eq!(g.head(&alice(), "r").unwrap(), 1, "{name}: stored");
        let rows = g.admin_refusals(&admin(), 10).unwrap();
        assert!(
            rows.iter()
                .any(|r| r.rule == "harness-capability" && r.operation == *operation),
            "{name}: {rows:?}"
        );
    }
}

#[test]
fn the_refusal_names_join_as_the_next_step() {
    let g = gated();
    let text = g.post(&bob(), "r", "hi").unwrap_err().to_string();
    assert!(text.contains("klatch join r"), "{text}");
}

#[test]
fn a_member_that_joined_with_the_capability_keeps_every_call() {
    for (name, _, act) in SEATS {
        let g = gated();
        g.join_with_harness(&bob(), "r", &claude()).unwrap();
        act(&g).unwrap_or_else(|e| panic!("{name}: {e}"));
    }
}

/// Setting a requirement does not remove anyone: it is judged when a member is seated.
#[test]
fn a_member_seated_before_the_requirement_was_set_keeps_every_call() {
    for (name, _, act) in SEATS {
        let g = open();
        g.join(&alice(), "r").unwrap();
        g.join(&bob(), "r").unwrap();
        g.post(&alice(), "r", "one").unwrap();
        g.admin_set_room_require(&admin(), "r", Some(SPEC)).unwrap();
        act(&g).unwrap_or_else(|e| panic!("{name}: {e}"));
    }
}

#[test]
fn a_flag_mode_room_and_a_lifted_requirement_refuse_none_of_them() {
    for (name, _, act) in SEATS {
        let g = open();
        g.post(&alice(), "r", "one").unwrap();
        g.admin_set_room_require(&admin(), "r", Some("flag:pre-action-enforcement"))
            .unwrap();
        act(&g).unwrap_or_else(|e| panic!("flag {name}: {e}"));
        let g = gated();
        g.admin_set_room_require(&admin(), "r", None).unwrap();
        act(&g).unwrap_or_else(|e| panic!("lifted {name}: {e}"));
    }
}

#[test]
fn a_requirement_this_build_cannot_read_seats_nobody_new_and_keeps_the_seated() {
    for (name, _, act) in SEATS {
        let g = gated();
        g.store_for_tests()
            .policy_set("room:r:require", Some("flag:telepathy"), 1)
            .unwrap();
        g.post(&alice(), "r", "still here").unwrap();
        let e = match act(&g) {
            Ok(()) => panic!("{name}: admitted"),
            Err(e) => e,
        };
        assert_eq!(rule_of(e), "harness-capability", "{name}");
        assert!(!seated(&g, "bob"), "{name}: seated");
    }
}

/// A name with no message and no member: a post, a status or a mute would make the room and seat the caller.
#[test]
fn a_call_that_would_make_a_gated_room_is_refused_and_makes_nothing() {
    let acts: [(&str, Act); 3] = [
        ("post", |g| g.post(&bob(), "r", "hi").map(drop)),
        ("status", |g| g.set_status(&bob(), "r", "here")),
        ("mute", |g| g.set_muted(&bob(), "r", true)),
    ];
    for (name, act) in acts {
        let g = open();
        g.admin_set_room_require(&admin(), "r", Some(SPEC)).unwrap();
        assert_eq!(
            rule_of(act(&g).unwrap_err()),
            "harness-capability",
            "{name}"
        );
        assert!(g.who(&alice(), "r").unwrap().is_empty(), "{name}");
        assert_eq!(g.head(&alice(), "r").unwrap(), 0, "{name}");
        let audit = g.admin_audit(&admin(), 20).unwrap();
        assert!(!audit.iter().any(|a| a.action == "create-room"), "{name}");
    }
}

/// The calls that write no member row are outside the requirement.
#[test]
fn a_look_that_seats_nobody_is_not_refused() {
    let g = gated();
    g.who(&bob(), "r").unwrap();
    g.head(&bob(), "r").unwrap();
    g.tail(&bob(), "r", (0, 10)).unwrap();
    g.board(&bob(), "r").unwrap();
    g.claims(&bob(), "r").unwrap();
    g.history(&bob(), "r", crate::gateway::HistoryRange::default())
        .unwrap();
    assert!(!seated(&g, "bob"));
}

/// A librarian's peek writes no member row (#499, #750), so the requirement does not reach it.
#[test]
fn a_librarian_still_peeks_without_a_seat() {
    let g = gated();
    g.admin_set_librarian(&admin(), "bob", true).unwrap();
    assert_eq!(g.read(&bob(), "r", false).unwrap().len(), 1);
    assert_eq!(g.wait_poll(&bob(), "r").unwrap().len(), 1);
    g.wake_summary(&bob(), "r").unwrap();
    assert!(!seated(&g, "bob"));
}

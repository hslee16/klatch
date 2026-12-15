//! Dynamic seats (#2771): a seat a parent spawns for a child session, names, and releases. This is the pure part: the
//! rules that decide a spawn and a release, and the one fixed line the parent is told. The store keeps the records.

use super::{SeatRecord, shown};

/// The kind word of a seat a parent spawned.
pub const KIND_DYNAMIC: &str = "dynamic";

/// The most unreleased dynamic seats one parent holds at once (owner decision 2026-12-15).
pub const MAX_DYNAMIC_PER_PARENT: i64 = 8;

/// A spawn that would pass the cap.
pub const RULE_CAP: &str = "seat-cap";
/// A spawn of a name that already has a seat or a member.
pub const RULE_EXISTS: &str = "seat-exists";
/// A claim or release of a dynamic seat its parent already released.
pub const RULE_RELEASED: &str = "seat-released";
/// A claim of a dynamic seat without `KLATCH_SEAT=dynamic`, or `KLATCH_SEAT=dynamic` for a name nobody spawned.
pub const RULE_NOT_SPAWNED: &str = "seat-not-spawned";
/// A release by a member that is not the seat's parent.
pub const RULE_NOT_PARENT: &str = "seat-not-parent";

/// What a spawn came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpawnOutcome {
    Spawned,
    Refused(&'static str),
}

/// What a release came to: `unread` is the count of messages the child had not read, forwarded to the parent as a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReleaseOutcome {
    Released { unread: i64 },
    Refused(&'static str),
}

/// Why a spawn is refused, if it is: the name is taken (a seat of any kind, or a member), or the parent holds the cap
/// of unreleased children (`live_children`).
pub fn spawn_rule(
    existing: Option<&SeatRecord>,
    member_exists: bool,
    live_children: i64,
) -> Option<&'static str> {
    if existing.is_some() || member_exists {
        return Some(RULE_EXISTS);
    }
    (live_children >= MAX_DYNAMIC_PER_PARENT).then_some(RULE_CAP)
}

/// Why `parent` may not release `seat`, if it may not.
pub fn release_rule(seat: Option<&SeatRecord>, parent: &str) -> Option<&'static str> {
    let Some(seat) = seat.filter(|s| s.kind == KIND_DYNAMIC) else {
        return Some(RULE_NOT_SPAWNED);
    };
    if seat.parent != parent {
        return Some(RULE_NOT_PARENT);
    }
    (seat.released > 0).then_some(RULE_RELEASED)
}

/// The line the parent gets when a child it released had unread mail: a name and a count, never a message or a room.
pub fn forwarded_line(name: &str, unread: i64) -> String {
    let noun = if unread == 1 { "message" } else { "messages" };
    format!(
        "seat {} was released with {unread} unread {noun}; they stay in their rooms, not copied here",
        shown(name)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::KIND_PERSISTENT;

    fn seat(kind: &str, parent: &str, released: i64) -> SeatRecord {
        SeatRecord {
            name: "review-3".into(),
            kind: kind.into(),
            holder: String::new(),
            epoch: 0,
            takeover_policy: "same-user".into(),
            created: 1,
            seen: 0,
            parent: parent.into(),
            released,
        }
    }

    #[test]
    fn a_free_name_spawns_until_the_parent_holds_eight_unreleased_children() {
        assert_eq!(spawn_rule(None, false, 0), None);
        assert_eq!(spawn_rule(None, false, 7), None);
        assert_eq!(spawn_rule(None, false, 8), Some(RULE_CAP));
        assert_eq!(MAX_DYNAMIC_PER_PARENT, 8);
    }

    #[test]
    fn a_name_with_a_seat_of_any_kind_or_a_member_is_not_free() {
        let d = seat(KIND_DYNAMIC, "lead", 0);
        let released = seat(KIND_DYNAMIC, "lead", 5);
        let p = seat(KIND_PERSISTENT, "", 0);
        for s in [&d, &released, &p] {
            assert_eq!(spawn_rule(Some(s), false, 0), Some(RULE_EXISTS));
        }
        assert_eq!(spawn_rule(None, true, 0), Some(RULE_EXISTS));
        // a taken name is said before the cap
        assert_eq!(spawn_rule(None, true, 8), Some(RULE_EXISTS));
    }

    #[test]
    fn only_the_parent_releases_a_dynamic_seat_and_only_once() {
        let d = seat(KIND_DYNAMIC, "lead", 0);
        assert_eq!(release_rule(Some(&d), "lead"), None);
        assert_eq!(release_rule(Some(&d), "other"), Some(RULE_NOT_PARENT));
        assert_eq!(
            release_rule(Some(&seat(KIND_DYNAMIC, "lead", 9)), "lead"),
            Some(RULE_RELEASED)
        );
        assert_eq!(release_rule(None, "lead"), Some(RULE_NOT_SPAWNED));
        assert_eq!(
            release_rule(Some(&seat(KIND_PERSISTENT, "", 0)), "lead"),
            Some(RULE_NOT_SPAWNED)
        );
    }

    #[test]
    fn the_forwarded_line_has_a_name_and_a_count_and_nothing_else() {
        let line = forwarded_line("review-3", 4);
        assert!(line.starts_with("seat review-3 "), "{line}");
        assert!(line.contains("4 unread messages"), "{line}");
        assert!(forwarded_line("review-3", 1).contains("1 unread message;"));
        assert!(!line.contains('\n'), "{line}");
        // a name with control characters is shown flattened, never raw
        assert!(!forwarded_line("a\nb", 2).contains('\n'));
    }
}

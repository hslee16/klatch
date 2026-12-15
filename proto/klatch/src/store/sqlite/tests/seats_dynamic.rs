//! Dynamic seats (#2771): spawn, the cap, release by the parent, release when the parent ends, the forwarded count.
use super::*;
use crate::domain::{
    ClaimMode, KIND_DYNAMIC, MAX_DYNAMIC_PER_PARENT, RULE_CAP, RULE_EXISTS, RULE_NOT_PARENT,
    RULE_NOT_SPAWNED, RULE_RELEASED, ReleaseOutcome, SeatClaim, SeatOutcome, SpawnOutcome,
};
use crate::store::{ClaimRequest, MemberStore};

fn store() -> SqliteStore {
    SqliteStore::open_in_memory().unwrap()
}

fn audited(s: &SqliteStore, action: &str) -> i64 {
    s.conn
        .query_row(
            "SELECT COUNT(*) FROM admin_audit WHERE action=?1",
            [action],
            |r| r.get(0),
        )
        .unwrap()
}

fn child_claim<'a>(name: &'a str, session: &'a str) -> SeatClaim<'a> {
    SeatClaim {
        name,
        session,
        mode: ClaimMode::Implicit,
        proves_credential: false,
        was_here: false,
    }
}

#[test]
fn a_spawn_makes_an_unheld_dynamic_seat_that_records_its_parent_and_is_audited() {
    let s = store();
    assert_eq!(
        s.spawn_seat("review-3", "lead", 10).unwrap(),
        SpawnOutcome::Spawned
    );
    let seat = s.seat_record("review-3").unwrap().expect("a seat row");
    assert_eq!(seat.kind, KIND_DYNAMIC);
    assert_eq!((seat.parent.as_str(), seat.holder.as_str()), ("lead", ""));
    assert_eq!((seat.epoch, seat.released), (0, 0));
    assert_eq!(audited(&s, "seat-spawn"), 1);
}

#[test]
fn the_child_session_claims_the_spawned_seat_at_epoch_one_and_a_second_session_is_refused() {
    let s = store();
    s.spawn_seat("review-3", "lead", 10).unwrap();
    assert_eq!(
        s.claim_seat(&child_claim("review-3", "c1"), 11).unwrap(),
        SeatOutcome::Taken {
            epoch: 1,
            previous: String::new()
        }
    );
    assert!(matches!(
        s.claim_seat(&child_claim("review-3", "c2"), 12).unwrap(),
        SeatOutcome::Refused {
            rule: "seat-held",
            ..
        }
    ));
    assert_eq!(
        s.seat_record("review-3").unwrap().unwrap().kind,
        KIND_DYNAMIC
    );
}

#[test]
fn a_name_that_is_taken_is_refused_and_the_refusal_is_audited() {
    let s = store();
    s.join("lobby", "alice", 1).unwrap();
    assert_eq!(
        s.spawn_seat("alice", "lead", 10).unwrap(),
        SpawnOutcome::Refused(RULE_EXISTS)
    );
    s.spawn_seat("review-3", "lead", 10).unwrap();
    assert_eq!(
        s.spawn_seat("review-3", "other", 11).unwrap(),
        SpawnOutcome::Refused(RULE_EXISTS)
    );
    assert_eq!(audited(&s, "seat-refused"), 2);
    assert_eq!(s.seat_record("review-3").unwrap().unwrap().parent, "lead");
}

#[test]
fn a_parent_holds_at_most_eight_unreleased_dynamic_seats_and_a_release_frees_a_place() {
    let s = store();
    for n in 0..MAX_DYNAMIC_PER_PARENT {
        assert_eq!(
            s.spawn_seat(&format!("kid-{n}"), "lead", 10).unwrap(),
            SpawnOutcome::Spawned
        );
    }
    assert_eq!(
        s.spawn_seat("kid-9", "lead", 11).unwrap(),
        SpawnOutcome::Refused(RULE_CAP)
    );
    // the cap is per parent
    assert_eq!(
        s.spawn_seat("kid-9", "other", 11).unwrap(),
        SpawnOutcome::Spawned
    );
    s.release_dynamic_seat("kid-0", "lead", 12).unwrap();
    assert_eq!(
        s.spawn_seat("kid-10", "lead", 13).unwrap(),
        SpawnOutcome::Spawned
    );
}

#[test]
fn only_the_parent_releases_and_a_release_closes_the_seat_to_every_claim() {
    let s = store();
    s.spawn_seat("review-3", "lead", 10).unwrap();
    s.claim_seat(&child_claim("review-3", "c1"), 11).unwrap();
    assert_eq!(
        s.release_dynamic_seat("review-3", "other", 12).unwrap(),
        ReleaseOutcome::Refused(RULE_NOT_PARENT)
    );
    assert_eq!(
        s.release_dynamic_seat("nobody", "lead", 12).unwrap(),
        ReleaseOutcome::Refused(RULE_NOT_SPAWNED)
    );
    assert_eq!(
        s.release_dynamic_seat("review-3", "lead", 13).unwrap(),
        ReleaseOutcome::Released { unread: 0 }
    );
    let seat = s.seat_record("review-3").unwrap().unwrap();
    assert_eq!((seat.holder.as_str(), seat.released), ("", 13));
    assert!(matches!(
        s.claim_seat(&child_claim("review-3", "c1"), 14).unwrap(),
        SeatOutcome::Refused {
            rule: RULE_RELEASED,
            ..
        }
    ));
    assert_eq!(
        s.release_dynamic_seat("review-3", "lead", 15).unwrap(),
        ReleaseOutcome::Refused(RULE_RELEASED)
    );
    assert_eq!(audited(&s, "seat-release"), 1);
}

#[test]
fn the_childs_own_session_end_clears_the_holder_but_does_not_release_the_seat() {
    let s = store();
    s.spawn_seat("review-3", "lead", 10).unwrap();
    s.claim_seat(&child_claim("review-3", "c1"), 11).unwrap();
    assert!(s.release_seat("review-3", "c1", 12).unwrap());
    let seat = s.seat_record("review-3").unwrap().unwrap();
    assert_eq!((seat.holder.as_str(), seat.released), ("", 0));
    // a restarted child session claims it again
    assert!(matches!(
        s.claim_seat(&child_claim("review-3", "c2"), 13).unwrap(),
        SeatOutcome::Taken { epoch: 2, .. }
    ));
}

#[test]
fn a_release_releases_the_childs_claims_and_counts_its_unread_mail_for_the_parent_once() {
    let s = store();
    s.join("lobby", "lead", 1).unwrap();
    s.spawn_seat("review-3", "lead", 2).unwrap();
    s.join("lobby", "review-3", 3).unwrap();
    s.claim(
        &ClaimRequest::new(("lobby", "review-3"), "src/a.rs", 600, ""),
        4,
    )
    .unwrap();
    s.post(Seat::new("lobby", "lead"), "one", 5).unwrap();
    s.post(Seat::new("lobby", "lead"), "two", 6).unwrap();
    assert_eq!(
        s.release_dynamic_seat("review-3", "lead", 7).unwrap(),
        ReleaseOutcome::Released { unread: 2 }
    );
    assert!(s.claims("lobby", 8).unwrap().is_empty(), "claims released");
    assert_eq!(
        s.take_seat_forwards("lead").unwrap(),
        vec![("review-3".to_string(), 2)]
    );
    assert!(s.take_seat_forwards("lead").unwrap().is_empty(), "once");
    assert!(s.take_seat_forwards("other").unwrap().is_empty());
}

#[test]
fn a_release_with_no_unread_mail_forwards_nothing() {
    let s = store();
    s.spawn_seat("review-3", "lead", 2).unwrap();
    s.release_dynamic_seat("review-3", "lead", 3).unwrap();
    assert!(s.take_seat_forwards("lead").unwrap().is_empty());
}

#[test]
fn a_parent_that_ends_releases_its_unreleased_children_and_forwards_nothing() {
    let s = store();
    s.join("lobby", "lead", 1).unwrap();
    for n in ["a", "b", "c"] {
        s.spawn_seat(n, "lead", 2).unwrap();
        s.join("lobby", n, 3).unwrap();
    }
    s.spawn_seat("z", "other", 2).unwrap();
    s.release_dynamic_seat("c", "lead", 4).unwrap();
    s.post(Seat::new("lobby", "lead"), "hello", 5).unwrap();
    assert_eq!(s.release_children_of("lead", 6).unwrap(), 2);
    assert_eq!(s.seat_record("a").unwrap().unwrap().released, 6);
    assert_eq!(s.seat_record("b").unwrap().unwrap().released, 6);
    assert_eq!(s.seat_record("c").unwrap().unwrap().released, 4, "kept");
    assert_eq!(s.seat_record("z").unwrap().unwrap().released, 0);
    assert!(s.take_seat_forwards("lead").unwrap().is_empty());
    assert_eq!(s.release_children_of("lead", 7).unwrap(), 0);
}

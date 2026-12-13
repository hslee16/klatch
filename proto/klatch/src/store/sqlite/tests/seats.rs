//! The seats table and the claim, fence and release of a seat (#2771).
use super::*;
use crate::domain::{ClaimMode, SEAT_LEASE_SECS, SeatClaim, SeatOutcome};
use crate::store::MemberStore;

fn claim<'a>(session: &'a str, mode: ClaimMode) -> SeatClaim<'a> {
    SeatClaim {
        name: "landing",
        session,
        mode,
        proves_credential: false,
        was_here: false,
    }
}

fn count(s: &SqliteStore, sql: &str) -> i64 {
    s.conn.query_row(sql, [], |r| r.get(0)).unwrap()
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

#[test]
fn the_first_claim_creates_the_seat_and_the_holder_claiming_again_keeps_the_epoch() {
    let s = SqliteStore::open_in_memory().unwrap();
    assert_eq!(
        s.claim_seat(&claim("s1", ClaimMode::Implicit), 10).unwrap(),
        SeatOutcome::Created { epoch: 1 }
    );
    let seat = s.seat_record("landing").unwrap().expect("a seat row");
    assert_eq!(
        (seat.holder.as_str(), seat.epoch, seat.kind.as_str()),
        ("s1", 1, "persistent")
    );
    assert_eq!(
        s.claim_seat(&claim("s1", ClaimMode::Implicit), 11).unwrap(),
        SeatOutcome::Held { epoch: 1 }
    );
    assert_eq!(audited(&s, "seat-claim"), 1);
}

#[test]
fn a_second_claim_on_a_live_holder_is_refused_names_it_and_is_audited() {
    let s = SqliteStore::open_in_memory().unwrap();
    s.claim_seat(&claim("s1", ClaimMode::Implicit), 10).unwrap();
    let out = s.claim_seat(&claim("s2", ClaimMode::Explicit), 50).unwrap();
    assert_eq!(
        out,
        SeatOutcome::Refused {
            rule: "seat-held",
            holder: "s1".into(),
            seen_ago: 40
        }
    );
    assert_eq!(s.seat_record("landing").unwrap().unwrap().holder, "s1");
    assert_eq!(audited(&s, "seat-refused"), 1);
    assert_eq!(
        count(&s, "SELECT COUNT(*) FROM refusals WHERE rule='seat-held'"),
        1
    );
}

#[test]
fn takeover_bumps_the_epoch_and_fences_the_displaced_session() {
    let s = SqliteStore::open_in_memory().unwrap();
    s.claim_seat(&claim("s1", ClaimMode::Implicit), 10).unwrap();
    let out = s.claim_seat(&claim("s2", ClaimMode::Takeover), 20).unwrap();
    assert_eq!(
        out,
        SeatOutcome::Taken {
            epoch: 2,
            previous: "s1".into()
        }
    );
    assert_eq!(audited(&s, "seat-takeover"), 1);
    let old = s.seat_superseded_by("landing", "s1", 21).unwrap();
    assert_eq!(old.map(|x| (x.holder, x.epoch)), Some(("s2".into(), 2)));
    assert!(s.seat_superseded_by("landing", "s2", 21).unwrap().is_none());
    assert!(
        s.seat_superseded_by("no-such-seat", "s1", 21)
            .unwrap()
            .is_none()
    );
}

#[test]
fn a_dead_holder_is_displaced_without_takeover_and_a_credentialed_seat_needs_its_credential() {
    let s = SqliteStore::open_in_memory().unwrap();
    s.claim_seat(&claim("s1", ClaimMode::Implicit), 0).unwrap();
    let late = SEAT_LEASE_SECS + 1;
    assert!(matches!(
        s.claim_seat(&claim("s2", ClaimMode::Implicit), late)
            .unwrap(),
        SeatOutcome::Taken { epoch: 2, .. }
    ));
    // a seat whose name has a credential is credentialed from its creation
    let c = SqliteStore::open_in_memory().unwrap();
    c.write(
        "INSERT INTO credentials(member,token_hash,clearance,parent,issued,expires) VALUES('landing',x'00','public','h',0,9999999999)",
        [],
    )
    .unwrap();
    c.claim_seat(&claim("s1", ClaimMode::Implicit), 0).unwrap();
    assert_eq!(
        c.seat_record("landing").unwrap().unwrap().takeover_policy,
        "credential"
    );
    let out = c.claim_seat(&claim("s2", ClaimMode::Takeover), 5).unwrap();
    assert!(
        matches!(
            out,
            SeatOutcome::Refused {
                rule: "seat-credential",
                ..
            }
        ),
        "{out:?}"
    );
    let ok = SeatClaim {
        proves_credential: true,
        ..claim("s2", ClaimMode::Takeover)
    };
    assert!(matches!(
        c.claim_seat(&ok, 6).unwrap(),
        SeatOutcome::Taken { epoch: 2, .. }
    ));
}

#[test]
fn only_the_holder_releases_and_the_seat_stays_unheld() {
    let s = SqliteStore::open_in_memory().unwrap();
    s.claim_seat(&claim("s1", ClaimMode::Implicit), 10).unwrap();
    assert!(!s.release_seat("landing", "s2", 11).unwrap());
    assert_eq!(s.seat_record("landing").unwrap().unwrap().holder, "s1");
    assert!(s.release_seat("landing", "s1", 12).unwrap());
    let seat = s.seat_record("landing").unwrap().unwrap();
    assert_eq!(seat.holder, "");
    assert_eq!(seat.epoch, 1);
    assert_eq!(audited(&s, "seat-release"), 1);
    assert_eq!(audited(&s, "seat-late-end"), 1);
    // the next claim of an unheld seat needs no takeover
    assert!(matches!(
        s.claim_seat(&claim("s3", ClaimMode::Implicit), 13).unwrap(),
        SeatOutcome::Taken { epoch: 2, .. }
    ));
}

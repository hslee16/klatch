//! Seats (#2771): the claim, the fence and the release of a durable name that a session holds. Every step that changes
//! or refuses a holder runs in one write transaction and keeps an audit row built from stored fields only.

use super::{SqliteStore, be};
use crate::domain::{
    ClaimMode, KIND_PERSISTENT, POLICY_CREDENTIAL, POLICY_SAME_USER, Result, SeatClaim,
    SeatOutcome, SeatRecord, settle,
};
use crate::store::{NewAudit, NewRefusal, PolicyStore};
use rusqlite::params;

fn from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<SeatRecord> {
    Ok(SeatRecord {
        name: r.get(0)?,
        kind: r.get(1)?,
        holder: r.get(2)?,
        epoch: r.get(3)?,
        takeover_policy: r.get(4)?,
        created: r.get(5)?,
        seen: r.get(6)?,
        parent: r.get(7)?,
        released: r.get(8)?,
    })
}

const SELECT: &str = "SELECT name,kind,holder_session,epoch,takeover_policy,created,seen,parent,released FROM seats WHERE name=?1";

impl SqliteStore {
    pub(super) fn do_seat(&self, name: &str) -> Result<Option<SeatRecord>> {
        self.optional(SELECT, params![name], from_row)
    }

    fn audit_seat(&self, action: &str, name: &str, detail: &str, now: i64) -> Result<()> {
        self.record_audit(&NewAudit::new(action, name, detail), now)
    }

    /// Settle a claim: decide by the rule, apply the answer and keep the audit row, all under one write lock.
    pub(super) fn do_claim_seat(&self, claim: &SeatClaim, now: i64) -> Result<SeatOutcome> {
        self.immediate(|| {
            let seat = self.do_seat(claim.name)?;
            let outcome = settle(seat.as_ref(), claim, now);
            let how = match claim.mode {
                ClaimMode::Implicit => "typed-name",
                ClaimMode::Explicit => "claim",
                ClaimMode::Takeover => "takeover",
            };
            match &outcome {
                SeatOutcome::Created { epoch } => {
                    let credentialed = self
                        .optional(
                            "SELECT 1 FROM credentials WHERE member=?1",
                            params![claim.name],
                            |r| r.get::<_, i64>(0),
                        )?
                        .is_some();
                    let policy = if credentialed {
                        POLICY_CREDENTIAL
                    } else {
                        POLICY_SAME_USER
                    };
                    self.exec(
                        "INSERT INTO seats(name,kind,holder_session,epoch,takeover_policy,created,seen) VALUES(?1,?2,?3,?4,?5,?6,?6)",
                        params![claim.name, KIND_PERSISTENT, claim.session, epoch, policy, now],
                    )?;
                    let detail = format!("holder={} epoch={epoch} via={how}", claim.session);
                    self.audit_seat("seat-claim", claim.name, &detail, now)?;
                }
                SeatOutcome::Held { .. } => {
                    self.exec(
                        "UPDATE seats SET seen=?2 WHERE name=?1",
                        params![claim.name, now],
                    )?;
                }
                SeatOutcome::Taken { epoch, previous } => {
                    self.exec(
                        "UPDATE seats SET holder_session=?2, epoch=?3, seen=?4, released=0 WHERE name=?1",
                        params![claim.name, claim.session, epoch, now],
                    )?;
                    let detail = format!(
                        "holder={} previous={previous} epoch={epoch} via={how}",
                        claim.session
                    );
                    self.audit_seat("seat-takeover", claim.name, &detail, now)?;
                }
                SeatOutcome::Refused {
                    rule,
                    holder,
                    seen_ago,
                } => {
                    let detail = format!(
                        "claimant={} holder={holder} seen_ago={seen_ago} rule={rule} via={how}",
                        claim.session
                    );
                    self.audit_seat("seat-refused", claim.name, &detail, now)?;
                    self.record_refusal(
                        &NewRefusal::new(claim.name, "", "seat-claim", rule),
                        now,
                    )?;
                }
            }
            Ok(outcome)
        })
    }

    /// The seat when `session` is not its holder; the holder's lease is renewed.
    pub(super) fn do_seat_superseded_by(
        &self,
        name: &str,
        session: &str,
        now: i64,
    ) -> Result<Option<SeatRecord>> {
        let Some(seat) = self.do_seat(name)? else {
            return Ok(None);
        };
        if seat.holder == session {
            self.exec(
                "UPDATE seats SET seen=?2 WHERE name=?1 AND holder_session=?3",
                params![name, now, session],
            )?;
            return Ok(None);
        }
        Ok(Some(seat))
    }

    /// Only the holder releases; any other session's end is recorded as itself and changes nothing.
    pub(super) fn do_release_seat(&self, name: &str, session: &str, now: i64) -> Result<bool> {
        self.immediate(|| {
            let released = self
                .conn
                .execute(
                    "UPDATE seats SET holder_session='', released=CASE WHEN kind='dynamic' THEN released ELSE ?3 END WHERE name=?1 AND holder_session=?2",
                    params![name, session, now],
                )
                .map_err(be)?
                > 0;
            let (action, detail) = if released {
                ("seat-release", format!("holder={session}"))
            } else {
                ("seat-late-end", format!("session={session}"))
            };
            self.audit_seat(action, name, &detail, now)?;
            Ok(released)
        })
    }
}

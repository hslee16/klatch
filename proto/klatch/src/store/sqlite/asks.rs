//! What a member is told about asks, once: asks of its own gone stale, escalated, or whose claim lapsed. Each report
//! is remembered in a table so the same ask is not reported twice.

use super::SqliteStore;
use crate::domain::{AskClaimants, OpenAsk, Result};
use crate::store::Seat;
use rusqlite::params;

/// Routing rows older than this are deleted as new ones are written: 30 days, like the claim events.
const ROUTE_MAX_AGE_SECS: i64 = 30 * 86_400;

/// An open ask of `member`'s that nobody has claimed for `after` seconds and that is not waiting on something
/// else (its asker owing an answer, or a working room in use).
fn is_stale(a: &OpenAsk, member: &str, now: i64, after: i64) -> bool {
    let waiting = a.claimed || a.waiting_on_asker.is_some() || a.room_active(now);
    a.sender == member && !waiting && now - a.ts >= a.stale_after(after)
}

/// An open ask of `member`'s that no helper is left for.
fn is_escalation(a: &OpenAsk, member: &str) -> bool {
    a.sender == member && a.no_capable_member()
}

impl SqliteStore {
    /// Whether any ask in `asks` is not yet in `table` for this member. A read.
    fn any_unreported<'a>(
        &self,
        table: &str,
        at: Seat,
        asks: impl Iterator<Item = &'a OpenAsk>,
    ) -> Result<bool> {
        let sql = format!("SELECT 1 FROM {table} WHERE room=?1 AND member=?2 AND seq=?3");
        for a in asks {
            let told = self.optional(&sql, params![at.room, at.member, a.seq], |_| Ok(()))?;
            if told.is_none() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Whether `report_stale` has an ask to tell. A read, as the other `_due` checks are.
    pub(super) fn stale_due(
        &self,
        at: Seat,
        open: &[OpenAsk],
        (now, after): (i64, i64),
    ) -> Result<bool> {
        let stale = open.iter().filter(|a| is_stale(a, at.member, now, after));
        self.any_unreported("asks_reported", at, stale)
    }

    pub(super) fn report_stale(
        &self,
        at: Seat,
        open: &[OpenAsk],
        (now, after): (i64, i64),
    ) -> Result<Vec<OpenAsk>> {
        let stale = open
            .iter()
            .filter(|a| is_stale(a, at.member, now, after))
            .cloned()
            .collect();
        self.report_once("asks_reported", (at.room, at.member), stale)
    }

    pub(super) fn escalation_due(&self, at: Seat, open: &[OpenAsk]) -> Result<bool> {
        let escalated = open.iter().filter(|a| is_escalation(a, at.member));
        self.any_unreported("asks_escalated", at, escalated)
    }

    pub(super) fn report_escalated(&self, at: Seat, open: &[OpenAsk]) -> Result<Vec<OpenAsk>> {
        let escalated = open
            .iter()
            .filter(|a| is_escalation(a, at.member))
            .cloned()
            .collect();
        self.report_once("asks_escalated", (at.room, at.member), escalated)
    }

    /// The holder and expiry of the lease that ran out on an ask of `member`'s that nobody holds now.
    fn lapse_of(&self, at: Seat, a: &OpenAsk, now: i64) -> Result<Option<(String, i64)>> {
        if a.sender != at.member || a.claimed {
            return Ok(None);
        }
        Ok(self
            .ask_lease(at.room, a.seq)?
            .filter(|(_, expires)| *expires <= now))
    }

    pub(super) fn lapse_due(&self, at: Seat, open: &[OpenAsk], now: i64) -> Result<bool> {
        for a in open {
            let Some((_, expires)) = self.lapse_of(at, a, now)? else {
                continue;
            };
            let told = self.optional(
                "SELECT 1 FROM asks_lapse_reported WHERE room=?1 AND member=?2 AND seq=?3 AND expires=?4",
                params![at.room, at.member, a.seq, expires],
                |_| Ok(()),
            )?;
            if told.is_none() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(super) fn report_lapsed(
        &self,
        at: Seat,
        open: &[OpenAsk],
        now: i64,
    ) -> Result<Vec<(OpenAsk, String)>> {
        let mut out = Vec::new();
        for a in open {
            let Some((owner, expires)) = self.lapse_of(at, a, now)? else {
                continue;
            };
            if self.report_lapse_once((at.room, at.member), a.seq, expires)? {
                out.push((a.clone(), owner));
            }
        }
        Ok(out)
    }

    /// The `member`'s own open asks that `wanted` picks and that were not reported to it before in `table`;
    /// remembers what it returns.
    pub(super) fn report_once(
        &self,
        table: &str,
        (room, member): (&str, &str),
        asks: Vec<OpenAsk>,
    ) -> Result<Vec<OpenAsk>> {
        let sql = format!("INSERT OR IGNORE INTO {table}(room,member,seq) VALUES(?1,?2,?3)");
        let mut fresh = Vec::new();
        for a in asks {
            if self.exec(&sql, params![room, member, a.seq])? == 1 {
                fresh.push(a);
            }
        }
        Ok(fresh)
    }

    pub(super) fn do_ask_claimants(&self, room: &str) -> Result<AskClaimants> {
        let unrecorded_to = self
            .optional(
                "SELECT seq FROM ask_claim_cutoffs WHERE room=?1",
                params![room],
                |r| r.get(0),
            )?
            .unwrap_or(0);
        let claims = self.rows(
            "SELECT seq,owner,since FROM ask_claimants WHERE room=?1",
            params![room],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        Ok(AskClaimants {
            unrecorded_to,
            claims,
        })
    }

    /// The holder and expiry of an ask's lease, if it has one.
    pub(super) fn ask_lease(&self, room: &str, seq: i64) -> Result<Option<(String, i64)>> {
        self.optional(
            "SELECT owner,expires FROM ask_leases WHERE room=?1 AND seq=?2",
            params![room, seq],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
    }

    /// Remember that `member` was told its ask's lease ran out at `expires`; whether this is the first time.
    pub(super) fn report_lapse_once(
        &self,
        (room, member): (&str, &str),
        seq: i64,
        expires: i64,
    ) -> Result<bool> {
        let n = self.exec(
            "INSERT OR IGNORE INTO asks_lapse_reported(room,member,seq,expires) VALUES(?1,?2,?3,?4)",
            params![room, member, seq, expires],
        )?;
        Ok(n == 1)
    }

    /// The members ask `seq` is addressed to, inserted once each.
    pub(super) fn insert_routes(
        &self,
        room: &str,
        seq: i64,
        to: &[(String, crate::domain::RouteKind)],
        now: i64,
    ) -> Result<()> {
        for (member, kind) in to {
            self.exec(
                "INSERT OR IGNORE INTO ask_routes(room,seq,member,kind,ts) VALUES(?1,?2,?3,?4,?5)",
                params![room, seq, member, kind.word(), now],
            )?;
        }
        Ok(())
    }

    pub(super) fn do_route_ask(
        &self,
        room: &str,
        seq: i64,
        to: &[(String, crate::domain::RouteKind)],
        now: i64,
    ) -> Result<bool> {
        self.immediate(|| {
            let first = self.exec(
                "INSERT OR IGNORE INTO ask_route_events(room,seq,outcome,n,ts) VALUES(?1,?2,'routed',?3,?4)",
                params![room, seq, to.len() as i64, now],
            )? == 1;
            if first {
                self.insert_routes(room, seq, to, now)?;
                let old = now - ROUTE_MAX_AGE_SECS;
                self.exec("DELETE FROM ask_routes WHERE ts<?1", params![old])?;
                self.exec("DELETE FROM ask_route_events WHERE ts<?1", params![old])?;
            }
            Ok(first)
        })
    }

    /// Every route of `room`, or with `open_of` only that member's routes of asks that have not ended. The member is
    /// tested on the primary key, so another member's rows cost no row or `settled_words` lookup (#2973).
    pub(super) fn do_ask_routes(
        &self,
        room: &str,
        open_of: Option<&str>,
    ) -> Result<Vec<crate::domain::AskRoute>> {
        self.rows(
            "SELECT seq,member,kind,ts FROM ask_routes r WHERE room=?1 AND (?2 IS NULL OR (member=?2 AND NOT EXISTS(SELECT 1 FROM settled_words s WHERE s.room=r.room AND s.seq=r.seq AND s.ask=r.seq))) ORDER BY seq,member",
            params![room, open_of],
            |r| {
                Ok(crate::domain::AskRoute {
                    seq: r.get(0)?,
                    member: r.get(1)?,
                    kind: crate::domain::RouteKind::parse(&r.get::<_, String>(2)?),
                    ts: r.get(3)?,
                })
            },
        )
    }

    pub(super) fn do_note_route_outcome(
        &self,
        room: &str,
        seq: i64,
        outcome: &str,
        n: i64,
        now: i64,
    ) -> Result<bool> {
        Ok(self.exec(
            "INSERT OR IGNORE INTO ask_route_events(room,seq,outcome,n,ts) VALUES(?1,?2,?3,?4,?5)",
            params![room, seq, outcome, n, now],
        )? == 1)
    }
}

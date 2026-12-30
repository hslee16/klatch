//! Taking a claim: the conflict check, the record of who is waiting for whom (so a conflict that closes a cycle is
//! recognised as a deadlock), and the short lease an `ask:<N>` claim carries.

use super::claim_chain::{Wait, cycle_names, reaches};
use super::claim_events::{ClaimEvent, ClaimKey};
use super::claim_lapses::Lapsed;
use super::{SqliteStore, WAIT_WINDOW_SECS};
use crate::domain::{
    AgedClaim, Error, PASSIVE_REASON, PassiveTaken, Result, SHARED_SCOPE, YIELD_WINDOW_SECS,
    claim_overlaps, due_milestone, scopes_collide,
};
use crate::store::ClaimRequest;
use rusqlite::params;

/// Everything one attempt to take a claim needs: the request and the moment.
pub(super) struct Attempt<'a> {
    pub(super) room: &'a str,
    pub(super) owner: &'a str,
    pub(super) scope: &'a str,
    pub(super) path: &'a str,
    pub(super) ttl: i64,
    pub(super) reason: &'a str,
    pub(super) anchor: &'a str,
    pub(super) now: i64,
}

/// A live claim.
pub(super) struct Held {
    pub(super) path: String,
    pub(super) owner: String,
    pub(super) expires: i64,
    pub(super) scope: String,
    /// When it was first held; 0 when unknown (#547).
    pub(super) since: i64,
}

/// Whether the live claim `h` refuses the attempt: another member's, overlapping, in a colliding scope.
fn refuses(h: &Held, req: &Attempt) -> bool {
    h.owner != req.owner && claim_overlaps(&h.path, req.path) && scopes_collide(&h.scope, req.scope)
}

/// A claim path is never empty (#1769): an empty path is the key of a deadlock mark in `claim_yields`, so a claim on
/// one would collide with the marks, and the batched mark read of the lapse sweep relies on there being none.
fn refuse_empty_path(path: &str) -> Result<()> {
    if path.is_empty() {
        return Err(Error::Invalid("a claim path is empty".into()));
    }
    Ok(())
}

/// Seconds a claim has been held, 0 when its start is unknown.
pub(super) fn held_for(since: i64, now: i64) -> i64 {
    if since > 0 { (now - since).max(0) } else { 0 }
}

/// The ask number in an `ask:<N>` claim path.
pub(super) fn ask_number(path: &str) -> Option<i64> {
    path.strip_prefix("ask:").and_then(|n| n.parse().ok())
}

#[cfg(test)]
thread_local! {
    /// Marks examined by `note_lapsed_yield_ends` (a test-only work counter, #1761).
    pub(super) static MATCH_WORK: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl SqliteStore {
    pub(super) fn live_claims(&self, room: &str) -> Result<Vec<Held>> {
        self.rows(
            "SELECT path,owner,expires,scope,since FROM claims WHERE room=?1",
            params![room],
            |r| {
                Ok(Held {
                    path: r.get(0)?,
                    owner: r.get(1)?,
                    expires: r.get(2)?,
                    scope: r.get(3)?,
                    since: r.get(4)?,
                })
            },
        )
    }

    /// The holders that refuse `req` and wait, directly or through others, for something the requester holds: the
    /// other parties to the deadlock the refusal closes, so a refusal closes a cycle when there is one (#648). Every
    /// holder that refuses counts, not only the one named: a cycle through the second of two holders is as much a
    /// deadlock (found by the model).
    fn cycle_holders(&self, req: &Attempt, held: &[Held]) -> Result<Vec<String>> {
        let waits = self.room_waits(req.room)?;
        Ok(held
            .iter()
            .filter(|h| refuses(h, req) && reaches(&h.owner, req.owner, &waits, held))
            .map(|h| h.owner.clone())
            .collect())
    }

    /// Mark the parties to a deadlock (#909): the requester and every holder on the cycle, as of now.
    fn mark_yield_parties(&self, req: &Attempt, holders: &[String]) -> Result<()> {
        for member in std::iter::once(req.owner).chain(holders.iter().map(String::as_str)) {
            self.exec(
                "INSERT INTO claim_yields(room,member,path,ts,taker) VALUES(?1,?2,'',?3,'')
                 ON CONFLICT(room,member,path) DO UPDATE SET ts=?3",
                params![req.room, member, req.now],
            )?;
        }
        Ok(())
    }

    /// A claim just taken by someone who is not the member that released an overlapping path inside the window after a
    /// deadlock: that release is now overwritten, as far as klatch can see (#909).
    fn note_overwrites(&self, req: &Attempt) -> Result<()> {
        let released: Vec<(String, String)> = self.rows(
            "SELECT member,path FROM claim_yields WHERE room=?1 AND path<>'' AND taker='' AND member<>?2 AND ts>=?3",
            params![req.room, req.owner, req.now - YIELD_WINDOW_SECS],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        for (member, path) in released
            .into_iter()
            .filter(|(_, p)| claim_overlaps(p, req.path))
        {
            self.exec(
                "UPDATE claim_yields SET taker=?4, ts=?5 WHERE room=?1 AND member=?2 AND path=?3",
                params![req.room, member, path, req.owner, req.now],
            )?;
        }
        Ok(())
    }

    /// Before `owner` releases `path` (#909): when it has a live claim there and was a party to a deadlock inside the
    /// window, remember the release so a take of the path by someone else is flagged.
    pub(super) fn do_note_yield_release(&self, key: ClaimKey<'_>, now: i64) -> Result<()> {
        let ClaimKey { room, owner, path } = key;
        self.immediate(|| {
            let live = self
                .optional(
                    "SELECT 1 FROM claims WHERE room=?1 AND path=?2 AND owner=?3 AND expires>?4",
                    params![room, path, owner, now],
                    |r| r.get::<_, i64>(0),
                )?
                .is_some();
            if live {
                self.note_yield_end(room, (owner, path), now)?;
            }
            Ok(())
        })
    }

    /// A claim of `owner` on `path` ended at `at` (released, lapsed, session end or anchor release, #1224): when the
    /// owner was a party to a deadlock inside the window before `at`, remember it so a take of the path by someone else
    /// is flagged. The caller removes the claim row; this only reads the deadlock mark.
    pub(super) fn note_yield_end(&self, room: &str, held: (&str, &str), at: i64) -> Result<()> {
        let owner = held.0;
        let marked = self
            .optional(
                "SELECT 1 FROM claim_yields WHERE room=?1 AND member=?2 AND path='' AND ts>=?3 AND ts<=?4",
                params![room, owner, at.saturating_sub(YIELD_WINDOW_SECS), at],
                |r| r.get::<_, i64>(0),
            )?
            .is_some();
        if marked {
            self.mark_yield_end(room, held, at)?;
        }
        Ok(())
    }

    /// Remember that `owner` ended its claim on `path` at `at` while it had a deadlock mark.
    fn mark_yield_end(&self, room: &str, held: (&str, &str), at: i64) -> Result<()> {
        let (owner, path) = held;
        self.exec(
            "INSERT INTO claim_yields(room,member,path,ts,taker) VALUES(?1,?2,?3,?4,'')
             ON CONFLICT(room,member,path) DO UPDATE SET ts=?4, taker=''",
            params![room, owner, path, at],
        )?;
        Ok(())
    }

    /// `note_yield_end` for every lapse of a sweep with one read of the deadlock marks, not one select per lapse
    /// (#1620): a mark is a `claim_yields` row with an empty path, and a lapse is marked when its holder has one in the
    /// window before the lease ended.
    pub(super) fn note_lapsed_yield_ends(&self, lapsed: &[Lapsed]) -> Result<()> {
        if lapsed.is_empty() {
            return Ok(());
        }
        // Invariant (#1769): no claim has an empty path (`take_claim` and `do_passive_claim` refuse one, as does the
        // gateway's `check_path`). A lapse with an empty path would write its own mark row (a mark is the row with an
        // empty path) mid-sweep, and the marks read once below would then differ from what the old per-lapse loop saw.
        debug_assert!(
            lapsed.iter().all(|l| !l.path.is_empty()),
            "a lapse with an empty path"
        );
        let marks = self.lapsed_marks(lapsed)?;
        // keyed by (room, member), so a lapse looks at the mark of its own holder only; the schema allows one mark per
        // key (the primary key is room, member, path and a mark's path is empty)
        let by_holder: std::collections::HashMap<(&str, &str), i64> = marks
            .iter()
            .map(|(room, member, ts)| ((room.as_str(), member.as_str()), *ts))
            .collect();
        for l in lapsed.iter().filter(|l| {
            by_holder
                .get(&(l.room.as_str(), l.owner.as_str()))
                .is_some_and(|ts| {
                    #[cfg(test)]
                    MATCH_WORK.with(|w| w.set(w.get() + 1));
                    *ts >= l.expires.saturating_sub(YIELD_WINDOW_SECS) && *ts <= l.expires
                })
        }) {
            self.mark_yield_end(&l.room, (&l.owner, &l.path), l.expires)?;
        }
        Ok(())
    }

    /// The deadlock marks `(room, member, ts)` that can mark one of `lapsed`: those of the rooms that lapsed and
    /// inside the span from the earliest lease end minus the window to the latest lease end (#1757), so the read
    /// grows with the sweep and not with every stale mark of every room. The caller still matches mark to lapse.
    pub(super) fn lapsed_marks(&self, lapsed: &[Lapsed]) -> Result<Vec<(String, String, i64)>> {
        let (Some(first), Some(last)) = (
            lapsed.iter().map(|l| l.expires).min(),
            lapsed.iter().map(|l| l.expires).max(),
        ) else {
            return Ok(Vec::new());
        };
        let mut rooms: Vec<&str> = lapsed.iter().map(|l| l.room.as_str()).collect();
        rooms.sort_unstable();
        rooms.dedup();
        let mut marks = Vec::new();
        // chunked: a sweep can lapse claims in more rooms than one statement has parameters
        for chunk in rooms.chunks(500) {
            let holes = vec!["?"; chunk.len()].join(",");
            let sql = format!(
                "SELECT room,member,ts FROM claim_yields WHERE path='' AND ts>=?1 AND ts<=?2 AND room IN ({holes})"
            );
            let lo = first.saturating_sub(YIELD_WINDOW_SECS);
            let args = [&lo as &dyn rusqlite::ToSql, &last]
                .into_iter()
                .chain(chunk.iter().map(|r| r as &dyn rusqlite::ToSql));
            marks.extend(self.rows(&sql, rusqlite::params_from_iter(args), |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?);
        }
        Ok(marks)
    }

    /// The claims flagged by `note_overwrites` that are still inside the window: `(path, previous, new)`, sorted.
    pub(super) fn standing_overwrites(
        &self,
        room: &str,
        now: i64,
    ) -> Result<Vec<(String, String, String)>> {
        self.rows(
            "SELECT path,member,taker FROM claim_yields WHERE room=?1 AND path<>'' AND taker<>'' AND ts>=?2
             ORDER BY path,member,taker",
            params![room, now - YIELD_WINDOW_SECS],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
    }

    fn room_waits(&self, room: &str) -> Result<Vec<Wait>> {
        self.rows(
            "SELECT member,path,scope FROM claim_waits WHERE room=?1",
            params![room],
            |r| {
                Ok(Wait {
                    member: r.get(0)?,
                    path: r.get(1)?,
                    scope: r.get(2)?,
                })
            },
        )
    }

    /// A claim just taken is a new hold edge: every waiter it now blocks waits for the new holder. When the holder
    /// waits, directly or through others, for something that waiter holds, the claim completed a cycle that no
    /// refusal closed, and the waiter is marked to be told (#648). One waiter per cycle: the cycle has one edge
    /// into the new holder.
    fn tell_completed_cycles(&self, req: &Attempt) -> Result<()> {
        let waits = self.room_waits(req.room)?;
        let held = self.live_claims(req.room)?;
        for w in waits.iter().filter(|w| {
            w.member != req.owner
                && claim_overlaps(&w.path, req.path)
                && scopes_collide(&w.scope, req.scope)
                && reaches(req.owner, &w.member, &waits, &held)
        }) {
            self.exec(
                "UPDATE claim_waits SET told=1 WHERE room=?1 AND member=?2 AND path=?3",
                params![req.room, w.member, w.path],
            )?;
        }
        Ok(())
    }

    /// Remember that the requester is waiting for the path, and say what refused it.
    fn refuse(&self, req: &Attempt, blocker: &Held, held: &[Held]) -> Result<Error> {
        self.exec(
            "INSERT INTO claim_waits(room,member,path,ts,scope) VALUES(?1,?2,?3,?4,?5)
             ON CONFLICT(room,member,path) DO UPDATE SET ts=?4, scope=?5, told=0",
            params![req.room, req.owner, req.path, req.now, req.scope],
        )?;
        let cycle = self.cycle_holders(req, held)?;
        let deadlock = !cycle.is_empty();
        let (mut names, mut via) = (Vec::new(), String::new());
        if deadlock {
            self.mark_yield_parties(req, &cycle)?;
            // Name only what the requester can see: members of this room on the chain and its own held path.
            let waits = self.room_waits(req.room)?;
            (names, via) = cycle_names(req, &blocker.owner, &cycle, &waits, held);
        }
        let reason = if deadlock {
            "deadlock"
        } else if blocker.scope == SHARED_SCOPE || req.scope == SHARED_SCOPE {
            "shared"
        } else if blocker.path == req.path {
            "same-path"
        } else {
            "overlap"
        };
        self.record_claim_event(
            req.now,
            &ClaimEvent {
                room: req.room,
                path: req.path,
                event: "refused",
                reason,
                held: 0,
                waited: None,
            },
        );
        self.open_claim_conflict(ClaimKey::new(req.room, req.owner, req.path), req.now);
        let ids = (req.room, blocker.owner.as_str(), req.owner);
        self.do_note_overlap(ids, (&blocker.path, blocker.since), req.now)?;
        Ok(Error::Conflict {
            path: blocker.path.clone(),
            owner: blocker.owner.clone(),
            secs_left: crate::domain::secs_between(blocker.expires, req.now),
            held_secs: held_for(blocker.since, req.now),
            deadlock,
            cycle: names,
            via,
        })
    }

    /// Taking the path ends this member's wait for it (and for anything it overlaps).
    fn end_waits(&self, req: &Attempt) -> Result<()> {
        let mine: Vec<String> = self.rows(
            "SELECT path FROM claim_waits WHERE room=?1 AND member=?2",
            params![req.room, req.owner],
            |r| r.get(0),
        )?;
        for w in mine.into_iter().filter(|w| claim_overlaps(w, req.path)) {
            self.exec(
                "DELETE FROM claim_waits WHERE room=?1 AND member=?2 AND path=?3",
                params![req.room, req.owner, w],
            )?;
        }
        Ok(())
    }

    /// When the owner's live claim on this path began and the milestone it was last told about: a claim taken again
    /// while it is still held keeps its age (expired rows were deleted by `attempt`, so a lapse starts afresh).
    fn prior_age(&self, req: &Attempt) -> Result<(i64, i64)> {
        let prior = self.optional(
            "SELECT since,age_noted FROM claims WHERE room=?1 AND owner=?2 AND path=?3",
            params![req.room, req.owner, req.path],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
        )?;
        Ok(match prior {
            Some((since, noted)) if since > 0 => (since, noted),
            _ => (req.now, 0),
        })
    }

    fn insert_claim(&self, req: &Attempt) -> Result<()> {
        let (since, noted) = self.prior_age(req)?;
        self.exec(
            "DELETE FROM claims WHERE room=?1 AND owner=?2 AND path=?3",
            params![req.room, req.owner, req.path],
        )?;
        if req.reason != crate::domain::PASSIVE_REASON {
            self.record_pr_claim((req.room, req.path), (req.owner, req.reason), since)?;
        }
        // the holder is back on this path (granted, renewed or passive): an older lapse of it no longer stands, even
        // after a later clean release (#1586)
        self.exec(
            "DELETE FROM claim_lapses WHERE room=?1 AND path=?2 AND owner=?3",
            params![req.room, req.path, req.owner],
        )?;
        // a note this owner left when it released the path is about that earlier claim: if this one lapses instead of
        // being released, the note must not be shown as if it were about this one (#315). A note left by another
        // owner stays for the next claimant. So does a merged note of a PR: anyone may claim under any name, and the
        // note is what says the PR is over (#2443).
        if self.merged_pr_note(req.room, req.path)?.is_none() {
            self.exec(
                "DELETE FROM claim_notes WHERE room=?1 AND path=?2 AND owner=?3",
                params![req.room, req.path, req.owner],
            )?;
        }
        self.exec(
            "INSERT INTO claims(room,path,owner,member,reason,expires,scope,anchor,ttl,since,age_noted) VALUES(?1,?2,?3,?3,?4,?5,?6,?7,?8,?9,?10)",
            params![req.room, req.path, req.owner, req.reason, req.now + req.ttl, req.scope, req.anchor, req.ttl, since, noted],
        )?;
        if let Some(seq) = ask_number(req.path) {
            // kept after the claim is gone: whose answer takes a decision off the user's list (#3253)
            self.exec(
                "INSERT OR IGNORE INTO ask_claimants(room,seq,owner,since) VALUES(?1,?2,?3,?4)",
                params![req.room, seq, req.owner, req.now],
            )?;
            self.exec(
                "INSERT INTO ask_leases(room,seq,owner,expires) VALUES(?1,?2,?3,?4)
                 ON CONFLICT(room,seq) DO UPDATE SET owner=?3, expires=?4",
                params![req.room, seq, req.owner, req.now + req.ttl],
            )?;
        }
        Ok(())
    }

    /// Delete the claims whose lease has lapsed, record each as an expiry (#1386) and return them.
    fn sweep_lapsed(&self, now: i64) -> Result<Vec<Lapsed>> {
        let lapsed: Vec<Lapsed> = self.rows(
            "SELECT room,path,owner,scope,since,expires,reason FROM claims WHERE expires<=?1",
            params![now],
            |r| {
                Ok(Lapsed {
                    passive: r.get::<_, String>(6)? == PASSIVE_REASON,
                    room: r.get(0)?,
                    path: r.get(1)?,
                    owner: r.get(2)?,
                    scope: r.get(3)?,
                    held: held_for(r.get(4)?, r.get(5)?),
                    expires: r.get(5)?,
                    since: r.get(4)?,
                })
            },
        )?;
        self.exec("DELETE FROM claims WHERE expires<=?1", params![now])?;
        self.record_lapses(&lapsed, now)?;
        self.note_lapsed_yield_ends(&lapsed)?;
        let events: Vec<ClaimEvent> = lapsed
            .iter()
            .map(|l| ClaimEvent {
                room: &l.room,
                path: &l.path,
                event: if l.passive {
                    "passive_expired"
                } else {
                    "expired"
                },
                reason: "",
                held: l.held,
                waited: None,
            })
            .collect();
        self.record_claim_events(now, &events);
        Ok(lapsed)
    }

    /// A new hold was granted (#1386): the grant, with the wait it ended, and a takeover when the claim it overlapped
    /// had just lapsed under another member.
    fn record_grant(&self, req: &Attempt, lapsed: &[Lapsed]) {
        let waited =
            self.close_claim_conflicts(ClaimKey::new(req.room, req.owner, req.path), req.now);
        let event = |event, held, waited| ClaimEvent {
            room: req.room,
            path: req.path,
            event,
            reason: "",
            held,
            waited,
        };
        self.record_claim_event(req.now, &event("granted", 0, waited));
        let taken = lapsed
            .iter()
            .filter(|l| {
                l.room == req.room
                    && l.owner != req.owner
                    && claim_overlaps(&l.path, req.path)
                    && scopes_collide(&l.scope, req.scope)
            })
            .map(|l| l.held)
            .max();
        if let Some(held) = taken {
            self.record_claim_event(req.now, &event("takeover", held, None));
        }
    }

    /// Take the claim or say what refused it. The outcome is a value, not an error, so that a refused attempt is
    /// still committed: it is remembered as a wait, which is what lets a later conflict be recognised as closing a
    /// cycle.
    fn attempt(&self, req: &Attempt) -> Result<std::result::Result<(), Error>> {
        let lapsed = self.sweep_lapsed(req.now)?;
        self.exec(
            "DELETE FROM claim_waits WHERE ts<?1",
            params![req.now - WAIT_WINDOW_SECS],
        )?;
        self.exec(
            "DELETE FROM claim_yields WHERE ts<?1",
            params![req.now - YIELD_WINDOW_SECS],
        )?;
        let held = self.live_claims(req.room)?;
        let blocker = held.iter().find(|h| refuses(h, req));
        if let Some(blocker) = blocker {
            return Ok(Err(self.refuse(req, blocker, &held)?));
        }
        let renewal = held
            .iter()
            .any(|h| h.owner == req.owner && h.path == req.path);
        self.end_waits(req)?;
        self.insert_claim(req)?;
        if !renewal {
            self.record_grant(req, &lapsed);
        }
        self.note_overwrites(req)?;
        self.tell_completed_cycles(req)?;
        Ok(Ok(()))
    }

    /// Take a passive claim (#1401) in one transaction: a refusal is returned as a value and records no wait, so the
    /// member that already edited the file never looks like it waits for the holder; a grant and a renewal are counted
    /// as passive events, not as explicit claims.
    pub(super) fn do_passive_claim(
        &self,
        request: &ClaimRequest,
        now: i64,
    ) -> Result<PassiveTaken> {
        refuse_empty_path(request.path)?;
        let attempt = Attempt {
            room: request.room,
            owner: request.owner,
            scope: request.scope,
            path: request.path,
            ttl: request.ttl,
            reason: request.reason,
            anchor: request.anchor,
            now,
        };
        let passive = |event, held| ClaimEvent {
            room: request.room,
            path: request.path,
            event,
            reason: "",
            held,
            waited: None,
        };
        self.immediate(|| {
            self.sweep_lapsed(now)?;
            let held = self.live_claims(attempt.room)?;
            if let Some(b) = held.iter().find(|h| refuses(h, &attempt)) {
                self.record_claim_event(now, &passive("passive_refused", 0));
                let ids = (attempt.room, b.owner.as_str(), attempt.owner);
                self.do_note_overlap(ids, (&b.path, b.since), now)?;
                return Ok(PassiveTaken::Refused {
                    owner: b.owner.clone(),
                    path: b.path.clone(),
                    held_secs: held_for(b.since, now),
                    secs_left: crate::domain::secs_between(b.expires, now),
                });
            }
            let renewal = held
                .iter()
                .any(|h| h.owner == attempt.owner && h.path == attempt.path);
            self.end_waits(&attempt)?;
            self.insert_claim(&attempt)?;
            self.record_claim_event(
                now,
                &passive(
                    if renewal {
                        "passive_renewed"
                    } else {
                        "passive_granted"
                    },
                    0,
                ),
            );
            self.note_overwrites(&attempt)?;
            self.tell_completed_cycles(&attempt)?;
            Ok(if renewal {
                PassiveTaken::Renewed
            } else {
                PassiveTaken::Granted
            })
        })
    }

    pub(super) fn take_claim(&self, request: &ClaimRequest, now: i64) -> Result<()> {
        refuse_empty_path(request.path)?;
        let attempt = Attempt {
            room: request.room,
            owner: request.owner,
            scope: request.scope,
            path: request.path,
            ttl: request.ttl,
            reason: request.reason,
            anchor: request.anchor,
            now,
        };
        self.immediate(|| self.attempt(&attempt))?
    }
}

impl SqliteStore {
    /// The member's waits marked by `tell_completed_cycles` that are still within the window and still on a cycle,
    /// each told once: the marks are cleared whether or not they are reported.
    pub(super) fn cycle_notices(
        &self,
        room: &str,
        member: &str,
        now: i64,
    ) -> Result<Vec<crate::domain::CycleNotice>> {
        // no mark, nothing to tell or to clear: no writer lock (#2383)
        let any_mark = || {
            let mark = self.optional(
                "SELECT 1 FROM claim_waits WHERE room=?1 AND member=?2 AND told=1 LIMIT 1",
                params![room, member],
                |_| Ok(()),
            )?;
            Ok(mark.is_some())
        };
        self.record_when_due(any_mark, || {
            let marked: Vec<(String, String)> = self.rows(
                "SELECT path,scope FROM claim_waits WHERE room=?1 AND member=?2 AND told=1 AND ts>=?3 ORDER BY path",
                params![room, member, now - WAIT_WINDOW_SECS],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            self.exec(
                "UPDATE claim_waits SET told=0 WHERE room=?1 AND member=?2 AND told=1",
                params![room, member],
            )?;
            let waits = self.room_waits(room)?;
            let mut held = self.live_claims(room)?;
            held.retain(|h| h.expires > now);
            let mut out = Vec::new();
            for (path, scope) in marked {
                // a holder that blocks the wait and waits, through others, for something this member holds
                let holder = held.iter().find(|h| {
                    h.owner != member
                        && claim_overlaps(&h.path, &path)
                        && scopes_collide(&h.scope, &scope)
                        && reaches(&h.owner, member, &waits, &held)
                });
                if let Some(h) = holder {
                    out.push(crate::domain::CycleNotice {
                        path,
                        holder: h.owner.clone(),
                    });
                }
            }
            Ok(out)
        })
    }

    /// The owner's live claims in the room that passed an age milestone since it was last told; marks each as told.
    /// Asks are left out: their leases are capped and have their own reminders.
    pub(super) fn aged_claims(&self, room: &str, owner: &str, now: i64) -> Result<Vec<AgedClaim>> {
        self.record_when_due(
            || Ok(!self.due_ages(room, owner, now)?.is_empty()),
            || {
                let mut aged = Vec::new();
                for (path, since, milestone) in self.due_ages(room, owner, now)? {
                    self.exec(
                        "UPDATE claims SET age_noted=?4 WHERE room=?1 AND owner=?2 AND path=?3",
                        params![room, owner, path, milestone],
                    )?;
                    aged.push(AgedClaim {
                        path,
                        held_secs: held_for(since, now),
                    });
                }
                Ok(aged)
            },
        )
    }

    /// The claims `aged_claims` would tell, as (path, held since, milestone passed). A read.
    fn due_ages(&self, room: &str, owner: &str, now: i64) -> Result<Vec<(String, i64, i64)>> {
        let rows: Vec<(String, i64, i64)> = self.rows(
            "SELECT path,since,age_noted FROM claims WHERE room=?1 AND owner=?2 AND expires>?3
                 AND since>0 AND path NOT LIKE 'ask:%' ORDER BY path",
            params![room, owner, now],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        Ok(rows
            .into_iter()
            .filter_map(|(path, since, noted)| {
                due_milestone(since, noted, now).map(|milestone| (path, since, milestone))
            })
            .collect())
    }
}

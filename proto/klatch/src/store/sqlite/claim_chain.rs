//! The wait-for graph a claim refusal is judged against: who waits for whom, whether a cycle closes, and the chain of
//! members and the requester's own path that name it (#1603).

use super::claims::{Attempt, Held};
use super::{SqliteStore, WAIT_WINDOW_SECS};
use crate::domain::{Result, claim_overlaps, scopes_collide};
use rusqlite::params;

/// A member's refused claim attempt, remembered as a wait.
pub(super) struct Wait {
    pub(super) member: String,
    pub(super) path: String,
    pub(super) scope: String,
}

/// The members `node` is waiting for: holders of a claim that overlaps something `node` waits for, in a scope
/// that collides with the wait.
pub(super) fn blockers<'a>(node: &str, waits: &[Wait], held: &'a [Held]) -> Vec<&'a str> {
    let mut out = Vec::new();
    for w in waits.iter().filter(|w| w.member == node) {
        let blocks = |h: &&Held| {
            h.owner != w.member
                && claim_overlaps(&h.path, &w.path)
                && scopes_collide(&h.scope, &w.scope)
        };
        out.extend(held.iter().filter(blocks).map(|h| h.owner.as_str()));
    }
    out
}

/// Whether `target` can be reached from `start` by following who waits for whom.
pub(super) fn reaches(start: &str, target: &str, waits: &[Wait], held: &[Held]) -> bool {
    chain(start, target, waits, held).is_some()
}

/// The members on a shortest wait chain from `start` to `target`, both included, in order (#1603).
pub(super) fn chain<'a>(
    start: &'a str,
    target: &str,
    waits: &[Wait],
    held: &'a [Held],
) -> Option<Vec<&'a str>> {
    let mut seen: Vec<&str> = vec![start];
    let mut paths: Vec<Vec<&str>> = vec![vec![start]];
    let mut next = 0;
    while next < paths.len() {
        let path = paths[next].clone();
        next += 1;
        let node = path[path.len() - 1];
        if node == target {
            return Some(path);
        }
        for b in blockers(node, waits, held) {
            if !seen.contains(&b) {
                seen.push(b);
                let mut p = path.clone();
                p.push(b);
                paths.push(p);
            }
        }
    }
    None
}

/// The members of the cycle a refusal closes, starting at a member that is in it (the named blocker when it is, else the
/// first holder in the cycle), and the requester's own path the last of them waits for.
pub(super) fn cycle_names(
    req: &Attempt,
    blocker: &str,
    cycle: &[String],
    waits: &[Wait],
    held: &[Held],
) -> (Vec<String>, String) {
    let start = cycle.iter().find(|m| *m == blocker).unwrap_or(&cycle[0]);
    let Some(c) = chain(start, req.owner, waits, held) else {
        return (Vec::new(), String::new());
    };
    let via = path_waited_for(c[c.len() - 2], req, waits, held).unwrap_or_default();
    (
        c[..c.len() - 1].iter().map(|m| m.to_string()).collect(),
        via,
    )
}

/// The refused member's own held path that `waiter` waits for: what closes the cycle on the requester's side.
pub(super) fn path_waited_for(
    waiter: &str,
    req: &Attempt,
    waits: &[Wait],
    held: &[Held],
) -> Option<String> {
    held.iter()
        .filter(|h| h.owner == req.owner)
        .find(|h| {
            waits.iter().any(|w| {
                w.member == waiter
                    && claim_overlaps(&h.path, &w.path)
                    && scopes_collide(&h.scope, &w.scope)
            })
        })
        .map(|h| h.path.clone())
}

impl SqliteStore {
    /// The waits standing at `now`, read only (#1725): each refused claim within the window, once for every live
    /// claim of another member that overlaps it in a colliding scope. A wait whose blockers are all gone is not listed.
    pub(super) fn standing_claim_waits(
        &self,
        room: &str,
        now: i64,
    ) -> Result<Vec<crate::domain::ClaimWait>> {
        let waits: Vec<(Wait, i64)> = self.rows(
            "SELECT member,path,scope,ts FROM claim_waits WHERE room=?1 AND ts>=?2 ORDER BY member,path",
            params![room, now - WAIT_WINDOW_SECS],
            |r| {
                Ok((
                    Wait {
                        member: r.get(0)?,
                        path: r.get(1)?,
                        scope: r.get(2)?,
                    },
                    r.get(3)?,
                ))
            },
        )?;
        let mut held = self.live_claims(room)?;
        held.retain(|h| h.expires > now);
        held.sort_by(|a, b| (&a.owner, &a.path).cmp(&(&b.owner, &b.path)));
        let mut out = Vec::new();
        for (w, ts) in &waits {
            for h in held.iter().filter(|h| {
                h.owner != w.member
                    && claim_overlaps(&h.path, &w.path)
                    && scopes_collide(&h.scope, &w.scope)
            }) {
                out.push(crate::domain::ClaimWait {
                    member: w.member.clone(),
                    path: w.path.clone(),
                    holder: h.owner.clone(),
                    claim: h.path.clone(),
                    waiting_secs: (now - ts).max(0),
                });
            }
        }
        Ok(out)
    }

    /// The cycles of waits standing at `now`, read only (#271): a wait (a refused claim within the window) whose
    /// blocking holder waits, directly or through others, for something the waiter holds is on a cycle. Waiters and
    /// holders joined by such an edge form one cycle's member set; each set is sorted, and the sets are sorted.
    pub(super) fn standing_wait_cycles(&self, room: &str, now: i64) -> Result<Vec<Vec<String>>> {
        let waits: Vec<Wait> = self.rows(
            "SELECT member,path,scope FROM claim_waits WHERE room=?1 AND ts>=?2",
            params![room, now - WAIT_WINDOW_SECS],
            |r| {
                Ok(Wait {
                    member: r.get(0)?,
                    path: r.get(1)?,
                    scope: r.get(2)?,
                })
            },
        )?;
        let mut held = self.live_claims(room)?;
        held.retain(|h| h.expires > now);
        let mut groups: Vec<Vec<String>> = Vec::new();
        for w in &waits {
            for h in held.iter().filter(|h| {
                h.owner != w.member
                    && claim_overlaps(&h.path, &w.path)
                    && scopes_collide(&h.scope, &w.scope)
                    && reaches(&h.owner, &w.member, &waits, &held)
            }) {
                let (a, b) = (w.member.clone(), h.owner.clone());
                let (hit, rest): (Vec<_>, Vec<_>) = groups
                    .drain(..)
                    .partition(|g| g.contains(&a) || g.contains(&b));
                groups = rest;
                let mut merged: Vec<String> = hit.into_iter().flatten().collect();
                merged.extend([a, b]);
                merged.sort();
                merged.dedup();
                groups.push(merged);
            }
        }
        groups.sort();
        Ok(groups)
    }
}

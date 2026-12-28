//! #3062: a room's owner caps how many PRs live `pr:` claims may hold there at once.

use std::collections::BTreeSet;

use super::*;
use crate::store::ClaimRequest;

/// The policy key prefix of a room's cap.
const PR_CAP: &str = "pr-cap:";

/// How many held PRs a refusal names.
const NAMED: usize = 5;

impl<S: Store> Gateway<S> {
    pub(super) fn room_pr_cap(&self, room: &str) -> Result<Option<usize>> {
        Ok(self
            .store
            .policy_get(&format!("{PR_CAP}{room}"))?
            .and_then(|v| v.parse().ok()))
    }

    /// The owner of `room` (its creator, the room grantor) sets or removes its cap on open PRs. Audited.
    pub fn set_room_pr_cap(&self, who: &Principal, room: &str, cap: Option<usize>) -> Result<()> {
        check_member(who)?;
        check_room(room)?;
        if cap == Some(0) {
            return Err(Error::Invalid("the cap is 1 or more, or off".into()));
        }
        self.authorize(who, &Operation::RoomPrCap { room: room.into() })?;
        self.check_own_record_live(who)?;
        if self.room_grantor(room)?.as_deref() != Some(who.member.as_str()) {
            let e = Error::Refused {
                rule: "room-owner".into(),
                reason: format!(
                    "only the owner of room {} sets its cap on open PRs",
                    shown(room)
                ),
            };
            self.note_refusal(who, (room, "set_room_pr_cap"), &e);
            return Err(e);
        }
        let now = self.now();
        let value = cap.map(|n| n.to_string());
        self.store.atomically(&mut || {
            self.store
                .policy_set(&format!("{PR_CAP}{room}"), value.as_deref(), now)?;
            let to = value.as_deref().unwrap_or("off");
            let detail = format!("{} set pr-cap of {room} to {to}", who.member);
            self.store.record_audit(
                &crate::store::NewAudit::new("room-pr-cap", room, &detail),
                now,
            )
        })
    }

    /// Take `request`, unless it is a `pr:` claim that would put the room over its cap. A PR that a live claim already
    /// holds is already counted, so the cap never refuses a claim on it. Only live claims count: one that lapsed
    /// frees its place.
    pub(super) fn claim_within_pr_cap(
        &self,
        who: &Principal,
        request: &ClaimRequest,
    ) -> Result<()> {
        let now = self.now();
        let (room, path) = (request.room, request.path);
        let cap = match path.starts_with("pr:") {
            true => self.room_pr_cap(room)?,
            false => None,
        };
        let Some(cap) = cap else {
            return self.store.claim(request, now);
        };
        // count and take under one write lock, so two claimants cannot both take the last place
        let mut taken = Ok(());
        let mut over = None;
        self.store.atomically(&mut || {
            let held: BTreeSet<String> = self
                .store
                .claims(room, now)?
                .into_iter()
                .map(|c| c.path)
                .filter(|p| p.starts_with("pr:"))
                .collect();
            if held.len() >= cap && !held.contains(path) {
                over = Some(held);
                return Ok(());
            }
            match self.store.claim(request, now) {
                Err(e @ Error::Backend(_)) => return Err(e),
                // a conflict is recorded by the attempt, so it must commit
                r => taken = r,
            }
            Ok(())
        })?;
        let Some(held) = over else {
            return taken;
        };
        let mut names: Vec<String> = held.iter().take(NAMED).map(shown).collect();
        if held.len() > NAMED {
            names.push(format!("{} more", held.len() - NAMED));
        }
        let e = Error::Refused {
            rule: "pr-cap".into(),
            reason: format!(
                "room {} holds at most {cap} open PRs ({} held); review or improve one of them instead, or release \
                 one that merged",
                shown(room),
                names.join(", ")
            ),
        };
        self.note_refusal(who, (room, "claim"), &e);
        Err(e)
    }
}

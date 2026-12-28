//! Claims on paths: taking, releasing and listing them.

use super::*;

impl<S: Store> Gateway<S> {
    /// Take a claim. A shared claim, like any `ask:<N>`, conflicts with every scope.
    pub fn claim(&self, who: &Principal, room: &str, spec: &ClaimSpec) -> Result<()> {
        let ClaimSpec {
            path,
            ttl,
            reason,
            shared,
            anchor,
        } = *spec;
        check_member(who)?;
        check_room(room)?;
        check_path(path)?;
        // a work item name is compared in one form, so `Design-Item:66 ` and `design-item:66` are one claim (#632)
        if crate::domain::reserved_with_invisible(path) {
            return Err(Error::Invalid(
                "bad claim path: a reserved name (merge:, ticket:, pr:, ask: and the like) takes no invisible characters"
                    .into(),
            ));
        }
        let path = crate::domain::canonical_claim_path(path);
        let path = path.as_str();
        // a work item name is trimmed above; any other path with a space at an end looks like the path without it (#1872)
        if crate::domain::edge_space(path) {
            return Err(Error::Invalid(
                "bad claim path: a leading or trailing space looks like the path without it; remove it"
                    .into(),
            ));
        }
        check_reason(reason)?;
        if let Some(a) = anchor
            && !valid_anchor(a)
        {
            return Err(Error::Invalid(format!("bad anchor: \"{}\"", shown(a))));
        }
        let op = Operation::Claim {
            room: room.into(),
            path: path.into(),
        };
        let may_pause = || self.may_write(who, &op);
        self.refuse_text(who, (room, "claim"), (reason, &may_pause))?;
        if ttl <= 0 {
            return Err(Error::Invalid("ttl must be positive".into()));
        }
        if ttl > crate::domain::CLAIM_MAX_SECS {
            return Err(Error::Invalid(format!(
                "ttl is at most {} seconds (24 hours); claim again to renew",
                crate::domain::CLAIM_MAX_SECS
            )));
        }
        self.authorize(who, &op)?;
        let ttl = crate::domain::claim_ttl(path, Some(ttl));
        // before the attempt deletes expired rows: a holder the probe finds alive keeps its claim (#304)
        self.settle_leases(&who.member)?;
        let member_scope = self.store.member_scope(&who.member)?;
        let scope = crate::domain::claim_scope(path, shared, member_scope.as_deref());
        let anchor = normalize_anchor(anchor.unwrap_or(""));
        self.claim_within_pr_cap(
            who,
            &ClaimRequest::new((room, &who.member), path, ttl, reason)
                .scoped(&scope)
                .anchored(&anchor),
        )?;
        // a member that claims is back at work: a `done` it set earlier no longer holds (#260)
        self.store
            .clear_done(Seat::new(room, &who.member), self.now())?;
        // a claim on an ask is the ask being taken: note it now, so a lease that runs out before anyone looks is a lapse
        if path.starts_with("ask:") {
            self.sweep_ask_routes(room);
        }
        Ok(())
    }

    /// The `possible_overwrite` stuck events of `room` (#909): a claim taken, inside the window, on a path another member
    /// released after a claim deadlock. By path, then names. Flag only; read only.
    pub(super) fn overwrite_events(
        &self,
        room: &str,
        now: i64,
    ) -> Result<Vec<crate::domain::StuckEvent>> {
        Ok(self
            .store
            .claim_overwrites(room, now)?
            .into_iter()
            .map(
                |(path, previous, new)| crate::domain::StuckEvent::PossibleOverwrite {
                    room: room.to_string(),
                    path: crate::domain::claim_label(&path),
                    previous,
                    new,
                },
            )
            .collect())
    }

    /// The `lapsed_claim` stuck events of `room` (#1339): named claims that lapsed unreleased, newest first, bounded.
    /// Flag only; read only.
    pub(super) fn lapsed_claim_events(
        &self,
        room: &str,
        now: i64,
    ) -> Result<Vec<crate::domain::StuckEvent>> {
        let window = (
            crate::domain::LAPSED_WINDOW_SECS,
            crate::domain::LAPSED_CLAIM_MAX,
        );
        Ok(self
            .store
            .lapsed_claims(room, now, window)?
            .into_iter()
            .map(
                |(path, holder, expires)| crate::domain::StuckEvent::LapsedClaim {
                    room: room.to_string(),
                    claim: crate::domain::claim_label(&path),
                    holder,
                    lapsed_secs: (now - expires).max(0),
                },
            )
            .collect())
    }

    pub fn release(&self, who: &Principal, room: &str, path: &str) -> Result<()> {
        check_member(who)?;
        check_room(room)?;
        check_release_path(path)?;
        let path = crate::domain::canonical_claim_path(path);
        let path = path.as_str();
        self.authorize(who, &Operation::release(room, path))?;
        self.store
            .note_yield_release(room, &who.member, path, self.now())?;
        self.store.release_at(room, &who.member, path, self.now())
    }

    /// `release` with a note on what the caller changed (#272): shown to members who saw the claim and returned to
    /// the next claimant. A note is one line of at most 300 characters.
    pub fn release_with_note(
        &self,
        who: &Principal,
        (room, path): (&str, &str),
        note: &str,
    ) -> Result<()> {
        check_member(who)?;
        check_room(room)?;
        check_release_path(path)?;
        let path = crate::domain::canonical_claim_path(path);
        let path = path.as_str();
        // the size comes first so the scrub floor never reads more than a note may hold (#1825)
        let flat_note = crate::domain::flat(note);
        if flat_note.chars().count() > 300 {
            return Err(Error::Invalid(
                "a release note is at most 300 characters".into(),
            ));
        }
        let op = Operation::release(room, path);
        let may_pause = || self.may_write(who, &op);
        self.refuse_text(who, (room, "release"), (note, &may_pause))?;
        let note = flat_note;
        self.authorize(who, &op)?;
        self.store
            .note_yield_release(room, &who.member, path, self.now())?;
        // only a releaser that could end a PR may change a merged note that stands on it (#2443)
        let confirming =
            path.starts_with("pr:") && self.release_confirms(&who.member, who.attribution)?;
        self.store.release_with(
            &Release::new((room, &who.member), path, note.trim())
                .attributed(who.attribution)
                .confirming(confirming)
                .opened(self.pr_opened(room, path)?),
            self.now(),
        )
    }

    /// The latest release of a path that carried a note.
    pub fn last_release(
        &self,
        who: &Principal,
        room: &str,
        path: &str,
    ) -> Result<Option<crate::domain::ReleaseNote>> {
        self.admit(who, room, Operation::claims(room))?;
        check_path(path)?;
        self.store
            .last_release(room, &crate::domain::canonical_claim_path(path))
    }

    /// Release every claim the caller holds, in every room (its session ended, #277). Only ever the caller's own.
    pub fn release_all(&self, who: &Principal) -> Result<usize> {
        check_member(who)?;
        self.check_not_replaced(who)?;
        self.store.release_member_claims(&who.member, self.now())
    }

    /// The member's own refused claims that a claim being taken by someone else turned into a cycle of waits, each
    /// given once (#648). The digest carries the same notices; this reads them without the other effects of a digest
    /// (it renews nothing and moves no cursor).
    pub fn cycle_notices(
        &self,
        who: &Principal,
        room: &str,
    ) -> Result<Vec<crate::domain::CycleNotice>> {
        self.admit(who, room, Operation::claims(room))?;
        self.store.deadlock_notices(room, &who.member, self.now())
    }

    /// Who waits on a live claim in the room (#1725): a read guarded like `claims`, names, paths and seconds only.
    pub fn claim_waiters(
        &self,
        who: &Principal,
        room: &str,
    ) -> Result<Vec<crate::domain::ClaimWait>> {
        self.admit(who, room, Operation::claims(room))?;
        self.store.claim_waits(room, self.now())
    }

    pub fn claims(&self, who: &Principal, room: &str) -> Result<Vec<Claim>> {
        self.admit(who, room, Operation::claims(room))?;
        self.settle_leases(&who.member)?;
        self.store.claims(room, self.now())
    }
}

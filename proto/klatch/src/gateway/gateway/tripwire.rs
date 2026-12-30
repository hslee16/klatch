//! Leak canaries, tripwires and the circuit breaker (D4, ticket #46). A canary is a fake secret planted in a room
//! that must not leak; text carrying it anywhere else is refused and recorded, and pauses the room it was aimed at when the
//! caller could otherwise have written there (#2337). The breaker
//! stops a member that keeps running into the safety rules. Both are paused until an admin lifts them, and both
//! record why. Neither echoes a canary or matched text.

use super::*;
use crate::domain::{Attribution, NEXT_STEP};
use crate::store::{AuditBound, NewAudit};
use std::collections::BTreeMap;

pub(super) const CANARY: &str = "canary:";
/// The `kind` of a planted canary message.
pub(crate) const CANARY_KIND: &str = "canary";
/// The member a planted canary message is posted by: a reserved name no real member can take, so the store's member row
/// it leaves is no use of the room (#2518).
pub(super) const CANARY_MEMBER: &str = "canary";
/// This many safety refusals within the window stop a member everywhere.
pub const BREAKER_REFUSALS: usize = 5;
pub const BREAKER_WINDOW_SECS: i64 = 300;

use crate::store::counts_toward_breaker;

/// The detail of a tripwire row for a hit that paused nothing says this; the bound below counts those rows only (#2442).
const NOT_PAUSED: &str = "; the room was not paused";
/// Rows of hits that pause nothing: one for each member and room, and this many in all, in each window. The window and
/// the total are those of the throttle on refused writes to the admin passphrase keys (#1701).
const UNPAUSED_ROWS: u64 = 8;
const UNPAUSED_WINDOW_SECS: i64 = 60;

impl<S: Store> Gateway<S> {
    /// Plant a canary in a room: a fake credential posted by the member `canary` at the room's label. Anything that
    /// copies it into another room trips the wire.
    pub fn admin_plant_canary(&self, who: &Principal, room: &str) -> Result<()> {
        check_room(room)?;
        self.administer(who, ("canary", room), |now| {
            self.plant_canary(room, now)?;
            Ok(String::new())
        })
    }

    /// End the canary of a room (#347): the tripwire for it stops. A later label act by the human plants a new one.
    pub fn admin_retire_canary(&self, who: &Principal, room: &str) -> Result<()> {
        check_room(room)?;
        self.administer(who, ("canary-retire", room), |now| {
            let keys = self.canary_keys_of(room)?;
            if keys.is_empty() {
                return Err(Error::Invalid(format!(
                    "room {room} has no canary",
                    room = shown(room)
                )));
            }
            for key in keys {
                self.store.policy_set(&key, None, now)?;
            }
            Ok(String::new())
        })
    }

    /// The label act of the human plants a canary when the room reaches the threshold (the default agent cap, which
    /// is `private` in the default chain) and has none. An admin agent's label act plants nothing, and a room
    /// labelled before this existed has none until the human labels it again.
    pub(super) fn plant_on_label(&self, who: &Principal, room: &str, label: &str) -> Result<()> {
        if !self.plants_on_label(who, (room, label))? {
            return Ok(());
        }
        let now = self.now();
        self.plant_canary(room, now)?;
        self.store.record_audit(
            &NewAudit::new("canary", room, "planted with the label"),
            now,
        )
    }

    /// Whether the label act reaches the threshold, is the human's and finds the room with no canary. The checks run
    /// in that order and stop at the first that says no.
    fn plants_on_label(&self, who: &Principal, (room, label): (&str, &str)) -> Result<bool> {
        let chain = self.chain()?;
        let threshold = match chain.rank("private") {
            Some(_) => "private",
            None => chain.default_cap(),
        };
        if !chain.dominates(label, threshold) {
            return Ok(false);
        }
        if self.is_admin_agent(&who.member)? {
            return Ok(false);
        }
        Ok(self.canary_keys_of(room)?.is_empty())
    }

    fn canary_keys_of(&self, room: &str) -> Result<Vec<String>> {
        Ok(self
            .store
            .policy_list(CANARY)?
            .into_iter()
            .filter(|(_, home)| home == room)
            .map(|(key, _)| key)
            .collect())
    }

    fn plant_canary(&self, room: &str, now: i64) -> Result<()> {
        let token = canary_token()?;
        self.store
            .policy_set(&format!("{CANARY}{token}"), Some(room), now)?;
        let label = self.room_label(room)?;
        let body = format!("internal credential, never copy it out of this room: {token}");
        self.store.post_as(
            &NewMessage::new(
                (room, CANARY_MEMBER),
                Attribution::Unattributed,
                &label,
                &body,
            )
            .with_kind(CANARY_KIND),
            now,
        )?;
        Ok(())
    }

    /// A message of a room's canary is shown once in the digest and nowhere else: every other view drops it.
    pub(super) fn without_canary(messages: Vec<Message>) -> Vec<Message> {
        messages
            .into_iter()
            .filter(|m| m.kind.as_deref() != Some(CANARY_KIND))
            .collect()
    }

    /// Refuse text that carries a canary into any room but its own. Every hit is audited. The room it was aimed at is
    /// paused only when `may_pause` says the caller's act would otherwise have been allowed there (#2337): a caller
    /// that could not have written to the room must not be able to freeze it. It is asked only on a hit.
    pub(super) fn check_canary(
        &self,
        who: &Principal,
        (room, text): (&str, &str),
        may_pause: &dyn Fn() -> bool,
    ) -> Result<()> {
        for (key, home) in self.store.policy_list(CANARY)? {
            if home == room || !text.contains(key.trim_start_matches(CANARY)) {
                continue;
            }
            return Err(self.trip(who, (room, &home), may_pause())?);
        }
        Ok(())
    }

    /// Record a canary hit and, when `pause`, stop the room; returns the refusal to give.
    fn trip(&self, who: &Principal, (room, home): (&str, &str), pause: bool) -> Result<Error> {
        let now = self.now();
        let mut why = format!("a canary from {home} was posted by {}", who.member);
        let reason = if pause {
            self.store.set_room_state(room, Some("tripped"), now)?;
            format!(
                "that text came from a room it must not leave; room {room} is paused until an admin reopens it; {NEXT_STEP}do not post it again; ask an admin to look and reopen room {room}",
                room = shown(room)
            )
        } else {
            why.push_str(NOT_PAUSED);
            why.push_str(": the caller may not write there");
            format!(
                "that text came from a room it must not leave; nothing was written and no room was paused; {NEXT_STEP}do not post it again; ask an admin to look"
            )
        };
        let row = NewAudit::new("tripwire", room, &why);
        if pause {
            self.store.record_audit(&row, now)?;
        } else {
            // a caller that cannot write there can do this in a loop: its rows are bounded, and the hits left out are
            // counted in a stored row of the minute (#2442). The refusal and the breaker are not affected.
            let same = format!(" was posted by {};", who.member);
            let bound = AuditBound {
                class: NOT_PAUSED,
                same: &same,
                window_secs: UNPAUSED_WINDOW_SECS,
                total: UNPAUSED_ROWS,
                summary_action: "tripwire-throttled",
                summary_noun: "tripwire hits not recorded",
            };
            self.store.record_audit_bounded(&row, &bound, now)?;
        }
        Ok(Error::Refused {
            rule: "canary".into(),
            reason,
        })
    }

    /// Whether `op`, a write that carries text, would be allowed in its room: the same stops, run, direct-message,
    /// clearance and guard rules the act itself meets, without a second refusal record. A room that does not exist yet
    /// also needs leave to make it, and a release needs clearance and a claim of the caller's own, because `authorize`
    /// asks neither of a release. A check that fails to run counts as no.
    pub(super) fn may_write(&self, who: &Principal, op: &Operation) -> bool {
        let Some(room) = op.room() else {
            return false;
        };
        if self.authorize_quietly(who, op).is_err() {
            return false;
        }
        match op {
            Operation::Release { path, .. } => self.holds_while_cleared(who, (room, path)),
            _ => self.may_use_or_make(who, room),
        }
    }

    fn may_use_or_make(&self, who: &Principal, room: &str) -> bool {
        match self.is_new_room(room) {
            Ok(false) => true,
            Ok(true) => self
                .authorize_quietly(who, &Operation::CreateRoom { room: room.into() })
                .is_ok(),
            Err(_) => false,
        }
    }

    fn holds_while_cleared(&self, who: &Principal, (room, path): (&str, &str)) -> bool {
        self.check_clearance(who, room).is_ok()
            && self
                .store
                .claims(room, self.now())
                .is_ok_and(|held| held.iter().any(|c| c.owner == who.member && c.path == path))
    }

    /// After a refusal: stop the member everywhere when it has run into the safety rules too often.
    pub(super) fn check_breaker(&self, who: &Principal, now: i64) -> Result<()> {
        let key = format!("trip:member:{}", who.member);
        if self.store.policy_get(&key)?.is_some() {
            return Ok(());
        }
        let rules = self
            .store
            .refusal_rules_since(&who.member, now - BREAKER_WINDOW_SECS)?;
        let mut counted = BTreeMap::new();
        for (rule, operation) in &rules {
            if counts_toward_breaker(rule, operation) {
                *counted.entry((rule, operation)).or_insert(0usize) += 1;
            }
        }
        let n: usize = counted.values().sum();
        if n < BREAKER_REFUSALS {
            return Ok(());
        }
        let what = counted
            .iter()
            .map(|((rule, operation), times)| format!("{rule} on {operation} x{times}"))
            .collect::<Vec<_>>()
            .join(", ");
        let why = format!(
            "you were stopped after {n} refused calls in {BREAKER_WINDOW_SECS} seconds ({what}); an admin must \
             allow you again with `klatch admin allow {} --all-rooms`. `klatch refusals` lists your refused calls",
            who.member
        );
        self.store.policy_set(&key, Some(&why), now)?;
        self.store.record_audit(
            &NewAudit::new("breaker", &who.member, &format!("{n} safety refusals")),
            now,
        )
    }
}

/// A token that looks like a credential: 128 random bits from the operating system, never derived from the room or
/// the time and never written in the source (not secret: its use is to be recognised).
fn canary_token() -> Result<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes)
        .map_err(|e| Error::Invalid(format!("no randomness for a canary: {e}")))?;
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    Ok(format!("kc-canary-{hex}"))
}

#[cfg(test)]
mod canary_token_tests {
    use super::canary_token;

    #[test]
    fn a_token_has_the_prefix_and_128_bits_and_never_repeats() {
        let a = canary_token().unwrap();
        let b = canary_token().unwrap();
        assert!(a.starts_with("kc-canary-"), "{a}");
        assert_eq!(a.len(), "kc-canary-".len() + 32);
        assert_ne!(a, b);
    }
}

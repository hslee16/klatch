//! Room-scoped clearance and the room grantor (#893, decision on #887, part of #180). Clearance is global per member
//! (`clearance:<member>`); a room grant (`room-clear:<room>:<member>`) lets one member read and post in one room up to
//! a label without raising its global clearance. The creator of a room is its initial grantor (`grantor:<room>`), and
//! the human names another or none (`klatch admin grantor`) and sets or revokes any grant (`klatch admin room-clear`).
//!
//! A grantor can give only what it holds, and the rules read nothing but the policy table and the roles, never a
//! message. A grant is refused unless every one of these holds, each its own rule so a refusal names the one that did:
//!
//! - `grantor`: the caller is the room's grantor now (a removed or replaced grantor grants nothing);
//! - `self-grant`: the grantee is not the grantor;
//! - `top-level`: the label is not the top of the chain;
//! - `agent-cap`: the label is no higher than the agent cap;
//! - `room-label`: the label is no higher than the room's label;
//! - `own-clearance`: the label is no higher than the grantor's own global clearance. Room grants are not passed on
//!   (not transitive): a grantor that is in a room only by a grant holds, as a grantor, its global clearance;
//! - `sealed-key` (#896): the room's label is sealed and the grantee's global clearance does not reach it. A room
//!   grant never carries a label key, so such a grant could not be read through; it is refused with the next step.
//!
//! The grantor must also pass the ordinary checks of the room (stops, its own clearance for the room) and its role
//! (a librarian or reviewer is refused). Every grant writes an audit row naming the grantor, grantee, room and
//! label; a refusal keeps a refusal row. A grant is read back only while it is a known label no higher than the
//! current agent cap, so lowering the cap or replacing the chain turns an old grant off (fail closed).

use super::policy::known_label;
use super::*;
use crate::domain::LabelChain;
use crate::store::NewAudit;

/// The frozen pre-refactor grant path, the differential oracle of `tests/grantor_diff.rs` (#1441).
#[cfg(test)]
#[path = "grantor_legacy.rs"]
mod legacy;

const GRANTOR: &str = "grantor:";
const GRANT: &str = "room-clear:";

/// One grant under check: the room, the member it goes to and the clearance label.
#[derive(Clone, Copy)]
struct Grant<'a> {
    room: &'a str,
    member: &'a str,
    label: &'a str,
}

fn refuse(rule: &str, reason: String) -> Error {
    Error::Refused {
        rule: rule.into(),
        reason,
    }
}

/// Rules `self-grant` and `top-level`: the grantee is not the grantor, and the label is not the top of the chain.
fn check_grantee_and_top(who: &Principal, grant: Grant, chain: &LabelChain) -> Result<()> {
    if grant.member == who.member {
        return Err(refuse(
            "self-grant",
            "a grantor cannot grant clearance to itself".into(),
        ));
    }
    if grant.label == chain.highest() {
        return Err(refuse(
            "top-level",
            format!(
                "{label} is the top level; no one is granted it",
                label = shown(grant.label)
            ),
        ));
    }
    Ok(())
}

/// Rule `room-label`: the label is no higher than the room's label.
fn check_room_label(grant: Grant, chain: &LabelChain, room_label: &str) -> Result<()> {
    if chain.dominates(room_label, grant.label) {
        return Ok(());
    }
    Err(refuse(
        "room-label",
        format!(
            "room {room} is labelled {room_label}; a grant there cannot be {label}",
            room = shown(grant.room),
            label = shown(grant.label),
            room_label = shown(room_label)
        ),
    ))
}

impl<S: Store> Gateway<S> {
    /// The room's grantor, if it has one.
    pub fn room_grantor(&self, room: &str) -> Result<Option<String>> {
        self.store.policy_get(&format!("{GRANTOR}{room}"))
    }

    /// The label a member holds in one room by a grant, if the stored grant is still good: a label the chain has, no
    /// higher than the agent cap and not the top level. Anything else is as if there were no grant.
    fn room_grant_of(&self, member: &str, room: &str) -> Result<Option<String>> {
        let Some(label) = self.store.policy_get(&format!("{GRANT}{room}:{member}"))? else {
            return Ok(None);
        };
        let chain = self.chain()?;
        let cap = self.cap(&chain)?;
        let good = chain.rank(&label).is_some()
            && label != chain.highest()
            && chain.dominates(&cap, &label);
        Ok(good.then_some(label))
    }

    /// What a member holds in `room`: the higher of its global clearance and its grant for that room.
    pub(super) fn clearance_in(&self, member: &str, room: &str) -> Result<String> {
        let global = self.clearance_of(member)?;
        let Some(grant) = self.room_grant_of(member, room)? else {
            return Ok(global);
        };
        let chain = self.chain()?;
        Ok(if chain.dominates(&grant, &global) {
            grant
        } else {
            global
        })
    }

    /// After a room is made: its creator is the grantor, and nothing a room of that name once had carries over.
    pub(super) fn open_room_grants(&self, room: &str, creator: &str) -> Result<()> {
        let now = self.now();
        for (key, _) in self.store.policy_list(&format!("{GRANT}{room}:"))? {
            self.store.policy_set(&key, None, now)?;
        }
        // a facilitator routes and never grants (#190): a room it creates starts with no grantor
        let grantor = (!self.is_facilitator(creator)?).then_some(creator);
        self.store
            .policy_set(&format!("{GRANTOR}{room}"), grantor, now)
    }

    /// The room grantor grants `member` a clearance of `label` in `room` only, within the rules in the module doc.
    pub fn grant_room_clearance(
        &self,
        who: &Principal,
        room: &str,
        member: &str,
        label: &str,
    ) -> Result<()> {
        check_member(who)?;
        check_room(room)?;
        if !valid_name(member) {
            return Err(Error::Invalid(format!(
                "bad member name: {}",
                shown(member)
            )));
        }
        self.authorize(
            who,
            &Operation::GrantClearance {
                room: room.into(),
                member: member.into(),
            },
        )?;
        known_label(&self.chain()?, label)?;
        // the checks and the writes are one store transaction (#897): a human's `grantor --off`, cap or label change
        // lands before it (and the grant is refused) or after it, never between the check and the write
        let mut refusal = None;
        self.store.atomically(&mut || {
            if let Err(e) = self.check_grant_rules(
                who,
                Grant {
                    room,
                    member,
                    label,
                },
            ) {
                refusal = Some(e);
                return Ok(());
            }
            let now = self.now();
            self.store
                .policy_set(&format!("{GRANT}{room}:{member}"), Some(label), now)?;
            let detail = format!("{} granted {label} to {member} in {room}", who.member);
            self.store.record_audit(
                &NewAudit::new("grant-clearance", &format!("{room}/{member}"), &detail),
                now,
            )
        })?;
        match refusal {
            // the refusal row is written after the transaction ends, so a refusal commits nothing else
            Some(e) => {
                self.note_refusal(who, (room, "grant_clearance"), &e);
                Err(e)
            }
            None => Ok(()),
        }
    }

    fn check_grant_rules(&self, who: &Principal, grant: Grant) -> Result<()> {
        let Grant { room, label, .. } = grant;
        let chain = self.chain()?;
        self.check_is_grantor(who, room)?;
        check_grantee_and_top(who, grant, &chain)?;
        self.check_grantable(label)?;
        let room_label = self.room_label(room)?;
        check_room_label(grant, &chain, &room_label)?;
        self.check_own_clearance(who, label, &chain)?;
        self.check_sealed_key(grant, &chain, &room_label)
    }

    /// Rule `grantor`: the caller is the room's grantor now.
    fn check_is_grantor(&self, who: &Principal, room: &str) -> Result<()> {
        if self.room_grantor(room)?.as_deref() == Some(who.member.as_str()) {
            return Ok(());
        }
        Err(refuse(
            "grantor",
            format!(
                "{} is not the grantor of room {room}; the person at the terminal names one (klatch admin grantor)",
                shown(&who.member),
                room = shown(room)
            ),
        ))
    }

    /// Rule `own-clearance`: the label is no higher than the grantor's own global clearance.
    fn check_own_clearance(&self, who: &Principal, label: &str, chain: &LabelChain) -> Result<()> {
        let own = self.clearance_of(&who.member)?;
        if chain.dominates(&own, label) {
            return Ok(());
        }
        Err(refuse(
            "own-clearance",
            format!(
                "you hold {own}; you cannot grant {label}",
                label = shown(label),
                own = shown(own)
            ),
        ))
    }

    /// Rule `sealed-key`: a room grant never hands out a label key (#896): the keys a process holds follow the global
    /// clearance, so a grantee without it would pass the room check and then fail closed on every read, and is refused
    /// here instead.
    fn check_sealed_key(&self, grant: Grant, chain: &LabelChain, room_label: &str) -> Result<()> {
        let Grant { room, member, .. } = grant;
        if !self.sealed_labels()?.iter().any(|l| l == room_label) {
            return Ok(());
        }
        let theirs = self.clearance_of(member)?;
        if chain.dominates(&theirs, room_label) {
            return Ok(());
        }
        Err(refuse(
            "sealed-key",
            format!(
                "room {room} is labelled {room_label}, which is sealed, and {member} holds {theirs} globally; a room grant never carries a label key, so {member} could not read it. Raise {member}'s clearance first (klatch admin clear {member} {room_label}), or leave this room ungranted",
                room = shown(room),
                member = shown(member),
                theirs = shown(theirs),
                room_label = shown(room_label)
            ),
        ))
    }

    /// Only the human: name `member` the grantor of `room` (replacing any other), or with `on` false take the role
    /// from `member` (nothing changes if another member holds it). A floor act: no agent, the admin agent included.
    pub fn admin_set_room_grantor(
        &self,
        who: &Principal,
        room: &str,
        member: &str,
        on: bool,
    ) -> Result<()> {
        check_room(room)?;
        if !valid_name(member) {
            return Err(Error::Invalid(format!(
                "bad member name: {}",
                shown(member)
            )));
        }
        self.administer(who, ("grantor", &format!("{room}/{member}={on}")), |now| {
            let key = format!("{GRANTOR}{room}");
            if on {
                self.store.policy_set(&key, Some(member), now)?;
            } else if self.room_grantor(room)?.as_deref() == Some(member) {
                self.store.policy_set(&key, None, now)?;
            }
            Ok(String::new())
        })
    }

    /// Only the human: set `member`'s grant in `room` to `label` (at most the agent cap, not the top level), or with
    /// `None` revoke it. A floor act.
    pub fn admin_set_room_clearance(
        &self,
        who: &Principal,
        room: &str,
        member: &str,
        label: Option<&str>,
    ) -> Result<()> {
        check_room(room)?;
        if !valid_name(member) {
            return Err(Error::Invalid(format!(
                "bad member name: {}",
                shown(member)
            )));
        }
        let shown = label.unwrap_or("none");
        self.administer(
            who,
            ("room-clear", &format!("{room}/{member}={shown}")),
            |now| {
                if let Some(label) = label {
                    self.check_grantable(label)?;
                }
                self.store
                    .policy_set(&format!("{GRANT}{room}:{member}"), label, now)?;
                Ok(String::new())
            },
        )
    }
}

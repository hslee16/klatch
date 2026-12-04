//! Frozen copy of the pre-refactor `grant_room_clearance` and `check_grant_rules` of `grantor.rs` (#1441, code health),
//! test only: the differential tests in `tests/grantor_diff.rs` compare the live grant path against it. Never edit this
//! file; it is the reference the refactor must match byte for byte.
#![allow(dead_code)]

use super::*;

impl<S: Store> Gateway<S> {
    pub(in crate::gateway::gateway) fn grant_room_clearance_old(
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
        let mut refusal = None;
        self.store.atomically(&mut || {
            if let Err(e) = self.check_grant_rules_old(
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
            Some(e) => {
                self.note_refusal(who, (room, "grant_clearance"), &e);
                Err(e)
            }
            None => Ok(()),
        }
    }

    fn check_grant_rules_old(&self, who: &Principal, grant: Grant) -> Result<()> {
        let Grant {
            room,
            member,
            label,
        } = grant;
        let refuse = |rule: &str, reason: String| Error::Refused {
            rule: rule.into(),
            reason,
        };
        let chain = self.chain()?;
        if self.room_grantor(room)?.as_deref() != Some(who.member.as_str()) {
            return Err(refuse(
                "grantor",
                format!(
                    "{} is not the grantor of room {room}; the person at the terminal names one (klatch admin grantor)",
                    shown(&who.member),
                    room = shown(room)
                ),
            ));
        }
        if member == who.member {
            return Err(refuse(
                "self-grant",
                "a grantor cannot grant clearance to itself".into(),
            ));
        }
        if label == chain.highest() {
            return Err(refuse(
                "top-level",
                format!(
                    "{label} is the top level; no one is granted it",
                    label = shown(label)
                ),
            ));
        }
        self.check_grantable(label)?;
        let room_label = self.room_label(room)?;
        if !chain.dominates(&room_label, label) {
            return Err(refuse(
                "room-label",
                format!(
                    "room {room} is labelled {room_label}; a grant there cannot be {label}",
                    room = shown(room),
                    label = shown(label),
                    room_label = shown(room_label)
                ),
            ));
        }
        let own = self.clearance_of(&who.member)?;
        if !chain.dominates(&own, label) {
            return Err(refuse(
                "own-clearance",
                format!(
                    "you hold {own}; you cannot grant {label}",
                    label = shown(label),
                    own = shown(own)
                ),
            ));
        }
        if self.sealed_labels()?.contains(&room_label) {
            let theirs = self.clearance_of(member)?;
            if !chain.dominates(&theirs, &room_label) {
                return Err(refuse(
                    "sealed-key",
                    format!(
                        "room {room} is labelled {room_label}, which is sealed, and {member} holds {theirs} globally; a room grant never carries a label key, so {member} could not read it. Raise {member}'s clearance first (klatch admin clear {member} {room_label}), or leave this room ungranted",
                        room = shown(room),
                        member = shown(member),
                        theirs = shown(theirs),
                        room_label = shown(room_label)
                    ),
                ));
            }
        }
        Ok(())
    }
}

//! Room creation and invites as a capability (#188, R47). Making a room (by joining or posting to one that does not
//! exist) and inviting a member are acts the guard decides and the audit records, with the member's name.
//!
//! The policy is `open` until the human says `granted` (`klatch admin room-creation granted`): with it, only a member
//! holding the capability (`klatch admin grant-rooms <member>`) may create a room or invite. Open is the default so
//! nothing changes for anyone who has not chosen otherwise (flipping the default is a human decision). Only the human
//! at a terminal sets either: both acts are outside the admin agent's list, and a member is refused them.

use super::*;
use crate::store::NewAudit;

const POLICY: &str = "room-creation";
const GRANT: &str = "room-cap:";
/// How many canary messages a room may hold and still count as unused: one per label act, in practice one. A room with
/// more is looked on as used, the safe side (the creation check is skipped, not added).
const MAX_PLANTED: usize = 32;

impl<S: Store> Gateway<S> {
    /// Only the human: require the capability to create rooms and invite (`on`), or leave it open to everyone.
    pub fn admin_set_room_creation_granted(&self, who: &Principal, on: bool) -> Result<()> {
        let target = if on { "granted" } else { "open" };
        self.administer(who, ("room-creation", target), |now| {
            self.store
                .policy_set(POLICY, on.then_some("granted"), now)?;
            Ok(String::new())
        })
    }

    /// Only the human: give a member the capability to create rooms and invite, or take it away.
    pub fn admin_grant_room_capability(
        &self,
        who: &Principal,
        member: &str,
        on: bool,
    ) -> Result<()> {
        if !valid_name(member) {
            return Err(Error::Invalid(format!(
                "bad member name: {}",
                shown(member)
            )));
        }
        self.administer(who, ("grant-rooms", &format!("{member}={on}")), |now| {
            self.store
                .policy_set(&format!("{GRANT}{member}"), on.then_some("yes"), now)?;
            Ok(String::new())
        })
    }

    /// Whether the member may create rooms and invite under the policy now in force.
    pub fn can_create_rooms(&self, member: &str) -> Result<bool> {
        if self.store.policy_get(POLICY)?.as_deref() != Some("granted") {
            return Ok(true);
        }
        Ok(self
            .store
            .policy_get(&format!("{GRANT}{member}"))?
            .is_some())
    }

    /// Refuse the two acts to a member without the capability; called for every operation by `check_role`.
    pub(super) fn check_room_capability(&self, who: &Principal, op: &Operation) -> Result<()> {
        let what = match op {
            Operation::CreateRoom { .. } => "create a room",
            Operation::Invite { .. } => "invite a member",
            _ => return Ok(()),
        };
        if self.can_create_rooms(&who.member)? {
            return Ok(());
        }
        Err(Error::Refused {
            rule: "room-capability".into(),
            reason: format!(
                "{} may not {what}; the person at the terminal grants that (klatch admin grant-rooms). \
                 For a need of two members, `klatch dm NAME TEXT` is free",
                shown(&who.member)
            ),
        })
    }

    /// Whether `room` has never been used: no member and no message. A direct-message room is made by `dm`, which has
    /// its own rules, so it is never a creation here.
    ///
    /// A call that only looks or moves the caller's own position (a read, a wait, a wake, an `ack`) asks this and
    /// writes nothing when it is true (#2339): a member row would make the name count as a room, and the `post` that
    /// follows would skip `check_creation` and the record of the creation. Those calls are frequent, so the message count is
    /// asked first and a room with messages costs one query.
    pub(super) fn is_new_room(&self, room: &str) -> Result<bool> {
        Ok(self.holds_no_message_but_canaries(room)?
            && self
                .store
                .members(room)?
                .iter()
                .all(|m| m.name == super::tripwire::CANARY_MEMBER)
            && self.dm_pair(room)?.is_none())
    }

    /// Whether `room` has no message, or only the canary messages the human's label act planted, and no member but the `canary` the store seats for them (#2518): that act is
    /// not a use of the room, so a canary alone must not make an unused name count as an existing room. If it did, the
    /// next member would skip the creation check, the `create-room` record and the grantor, and the grants an older
    /// room of the name left would stay (#2339). A room of more than `MAX_PLANTED` messages costs one query, a smaller one two.
    fn holds_no_message_but_canaries(&self, room: &str) -> Result<bool> {
        let head = self.store.head(room)?;
        if head == 0 {
            return Ok(true);
        }
        if head > MAX_PLANTED as i64 {
            return Ok(false);
        }
        let first = self.store.tail(room, 0, MAX_PLANTED)?;
        // seq is dense: fewer rows than the head means some were archived or removed, which is a use of the room
        Ok(first.len() as i64 == head
            && first
                .iter()
                .all(|m| m.kind.as_deref() == Some(super::tripwire::CANARY_KIND)))
    }

    /// Before an act that would make `room`: ask the guard. Returns whether it would be a creation.
    pub(super) fn check_creation(&self, who: &Principal, room: &str) -> Result<bool> {
        if !self.is_new_room(room)? {
            return Ok(false);
        }
        self.authorize(who, &Operation::CreateRoom { room: room.into() })?;
        Ok(true)
    }

    /// Run `write`, the first write of an act that `check_creation` answered `would_create` for, and keep who made the
    /// room. Two members can both be told that a name is new (#2508), so for them the room is looked at again under the
    /// store's write lock, and its first row, its grantor and its audit row are one transaction: the second member finds
    /// the room made and only uses it. A room that exists is written as before.
    pub(super) fn write_noting_creation<T>(
        &self,
        (who, room): (&Principal, &str),
        would_create: bool,
        write: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        if !would_create {
            return write();
        }
        let (mut write, mut written) = (Some(write), None);
        self.store.atomically(&mut || {
            let creates = self.is_new_room(room)?;
            written = write.take().map(|write| write()).transpose()?;
            if creates {
                self.note_creation(who, room)?;
            }
            Ok(())
        })?;
        written.ok_or_else(|| Error::Backend("the store did not run the write".into()))
    }

    /// Keep who made the room: its grantor and the audit row.
    fn note_creation(&self, who: &Principal, room: &str) -> Result<()> {
        self.open_room_grants(room, &who.member)?;
        let detail = format!("created by {}", who.member);
        self.store
            .record_audit(&NewAudit::new("create-room", room, &detail), self.now())
    }

    /// Refuse an invite to a room above the invitee's clearance (#189): the pointer would send the member where it is
    /// refused, and an inviter that cannot see clearances (the router) must not need to. Fails closed on an unknown label.
    fn check_invitee_clearance(&self, member: &str, room: &str) -> Result<()> {
        let chain = self.chain()?;
        let (label, held) = (self.room_label(room)?, self.clearance_in(member, room)?);
        if chain.dominates(&held, &label) {
            return Ok(());
        }
        let e = Error::Refused {
            rule: "clearance".into(),
            reason: format!(
                "room {room} is labelled {label}, above {member}'s clearance; no invite is posted",
                room = shown(room),
                label = shown(label),
                member = shown(member)
            ),
        };
        Err(e)
    }

    /// Invite `member` to `room` by posting a pointer in `via`, a room the member is already in. It joins nobody; the
    /// invited session decides. Needs the capability and is audited with the inviter's name.
    pub fn invite(&self, who: &Principal, member: &str, room: &str, via: &str) -> Result<()> {
        check_member(who)?;
        for (what, name) in [("member", member), ("room", room), ("room", via)] {
            if !valid_name(name) {
                return Err(Error::Invalid(format!("bad {what} name: {}", shown(name))));
            }
        }
        if member == who.member {
            return Err(Error::Invalid("you cannot invite yourself".into()));
        }
        let op = Operation::Invite {
            member: member.into(),
            room: room.into(),
        };
        self.authorize(who, &op)?;
        self.check_invitee_clearance(member, room)
            .inspect_err(|e| self.note_refusal(who, (room, "invite"), e))?;
        if !self.who(who, via)?.iter().any(|m| m.name == member) {
            return Err(Error::Invalid(format!(
                "{member} is not in room {via}, so there is nowhere to reach them; name a room you share with --via",
                via = shown(via),
                member = shown(member)
            )));
        }
        self.post(who, via, &invite_text(&who.member, member, room))?;
        let detail = format!("invited by {} in {via}", who.member);
        self.store.record_audit(
            &NewAudit::new("invite", &format!("{member}@{room}"), &detail),
            self.now(),
        )
    }
}

/// The text of an invite: names only, one pointer, and no way for the sender to add words (#133).
pub fn invite_text(from: &str, member: &str, room: &str) -> String {
    format!(
        "invite: @{member}, {from} invites you to room {room}. To accept, run `klatch join {room}`; to ignore it, do nothing."
    )
}

#[cfg(test)]
mod race_tests;

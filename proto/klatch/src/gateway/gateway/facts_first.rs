//! #3057: a room's owner opts it into facts-first briefings.

use super::*;

/// The policy key prefix of a room's facts-first switch.
const FACTS_FIRST: &str = "facts-first:";

impl<S: Store> Gateway<S> {
    /// Whether the owner of `room` opted it into facts-first briefings.
    pub fn room_facts_first(&self, room: &str) -> Result<bool> {
        Ok(self
            .store
            .policy_get(&format!("{FACTS_FIRST}{room}"))?
            .is_some())
    }

    /// The owner of `room` (its creator, the room grantor) switches facts-first briefings on or off. Audited.
    pub fn set_room_facts_first(&self, who: &Principal, room: &str, on: bool) -> Result<()> {
        check_member(who)?;
        check_room(room)?;
        self.authorize(who, &Operation::RoomFactsFirst { room: room.into() })?;
        self.check_own_record_live(who)?;
        if self.room_grantor(room)?.as_deref() != Some(who.member.as_str()) {
            let e = Error::Refused {
                rule: "room-owner".into(),
                reason: format!(
                    "only the owner of room {} sets how it is briefed",
                    shown(room)
                ),
            };
            self.note_refusal(who, (room, "set_room_facts_first"), &e);
            return Err(e);
        }
        let now = self.now();
        let state = if on { "on" } else { "off" };
        self.store.atomically(&mut || {
            self.store
                .policy_set(&format!("{FACTS_FIRST}{room}"), on.then_some("on"), now)?;
            let detail = format!("{} set facts-first of {room} to {state}", who.member);
            self.store.record_audit(
                &crate::store::NewAudit::new("room-facts-first", room, &detail),
                now,
            )
        })
    }
}

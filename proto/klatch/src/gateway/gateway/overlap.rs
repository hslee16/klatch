//! The holder's private `overlap:` note (#3062): left when another member's claim is refused (by the store) or an edit
//! is warned (here), and carried once in the holder's next digest. No room post.

use super::*;

impl<S: Store> Gateway<S> {
    /// `who` was warned off the claim `holder` took at `since`. Only a member that may claim the path leaves a note,
    /// and the path is the stored one, never one the caller names.
    pub fn note_overlap(
        &self,
        who: &Principal,
        (room, holder): (&str, &str),
        since: i64,
    ) -> Result<()> {
        check_member(who)?;
        check_room(room)?;
        let read = Operation::Read {
            room: room.into(),
            advance: false,
        };
        self.authorize_quietly(who, &read)?;
        let now = self.now();
        let claims = self.store.claims(room, now)?;
        for c in claims
            .iter()
            .filter(|c| c.owner == holder && c.since == since)
        {
            let op = Operation::Claim {
                room: room.into(),
                path: c.path.as_str().into(),
            };
            self.authorize_quietly(who, &op)?;
            self.store
                .note_overlap((room, holder, &who.member), (&c.path, since), now)?;
        }
        Ok(())
    }

    /// The lines for `member`'s untold notes in `room`. Telling never fails a hook.
    pub(super) fn overlap_lines(&self, room: &str, member: &str) -> Vec<String> {
        self.store
            .take_overlaps(room, member, self.now())
            .unwrap_or_default()
            .iter()
            .map(|(claimer, path)| crate::domain::overlap_line(claimer, path, room))
            .collect()
    }
}

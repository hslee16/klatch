//! The room tier of the stats (#3058): the counts of one room, for a member of it.

use super::*;

impl<S: Store> Gateway<S> {
    /// The counts of `room` for a member of it: messages, senders, asks, claims held, members who never posted. The same
    /// query as `klatch admin stats --room` (`UsageStats`), narrowed to the fields of `RoomStats`, so the two cannot drift.
    ///
    /// The reader must have joined the room (a member can already read every message there); anyone else is refused with
    /// one fixed sentence that names no room, member or number. A direct message room is read only by its two members
    /// (`check_dm` in `admit`). Read only: no cursor, no presence write. No message text is read into the answer.
    pub fn room_stats(&self, who: &Principal, room: &str) -> Result<crate::domain::RoomStats> {
        self.admit(who, room, Operation::read(room, false))?;
        if !self.store.rooms_of(&who.member)?.iter().any(|r| r == room) {
            return Err(Error::Refused {
                rule: "not-a-member".into(),
                reason: "room statistics are for the members of a room; join it first".into(),
            });
        }
        let opts = crate::domain::StatsOptions {
            room: Some(room.to_string()),
            since: None,
            top: crate::domain::ROOM_STATS_TOP,
            now: self.now(),
        };
        let usage = self.store.usage_stats_of(&opts)?;
        let mut stats = crate::domain::RoomStats::from_usage(room, &usage);
        stats.pr_cap = self.room_pr_cap(room)?.and_then(|n| i64::try_from(n).ok());
        Ok(stats)
    }
}

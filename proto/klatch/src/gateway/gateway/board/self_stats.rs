//! The member's own numbers (#3066, tier 1 of the stats tiers). The member is the caller's: no argument names one.

use super::*;

impl<S: Store> Gateway<S> {
    /// The caller's numbers for `room`, or with none for every room it joined, each from what it can already read (the
    /// board, claims, its own posts, `who` and recent history) and its own hook runs. A room whose reads are refused is
    /// left out, as `summary` leaves it out. No message text is in the answer.
    pub fn self_stats(
        &self,
        who: &Principal,
        room: Option<&str>,
    ) -> Result<crate::domain::SelfReport> {
        check_member(who)?;
        // an ended credential is refused, not answered with an empty report
        self.check_own_record_live(who)?;
        let rooms = match room {
            Some(room) => vec![room.to_string()],
            None => self.rooms(who)?,
        };
        let rooms = rooms
            .iter()
            .filter_map(|r| {
                let board = self.board(who, r).ok()?;
                let claims = self.claims(who, r).ok()?;
                let mut own = crate::domain::self_room(&who.member, self.now(), &board, &claims);
                own.posts = self.room_stats(who, r).ok().and_then(|s| {
                    crate::domain::own_posts(
                        &who.member,
                        &s.senders_top,
                        crate::domain::ROOM_STATS_TOP,
                    )
                });
                own.state = self
                    .who(who, r)
                    .ok()
                    .and_then(|ms| ms.into_iter().find(|m| m.name == who.member))
                    .and_then(|m| crate::domain::state_word(m.status.as_deref()?));
                let range = crate::gateway::HistoryRange {
                    last: Some(crate::domain::SELF_LOOK_BACK),
                    ..Default::default()
                };
                own.recent = self
                    .history(who, r, range)
                    .ok()
                    .map(|h| crate::domain::recent(&who.member, self.now(), &h.messages));
                Some(own)
            })
            .collect();
        // counted since the latest session start, which is what the hooks' budget counts (#1406)
        let runs = self.hook_runs(who, &who.member).ok();
        let hook_bytes = runs.as_ref().map(|runs| {
            let used: i64 = runs.iter().map(|r| r.since_start).sum();
            used.max(0) as u64
        });
        Ok(crate::domain::SelfReport {
            member: who.member.clone(),
            rooms,
            hook_bytes,
            time: runs
                .as_deref()
                .and_then(crate::domain::ActivityTime::from_runs),
        })
    }
}

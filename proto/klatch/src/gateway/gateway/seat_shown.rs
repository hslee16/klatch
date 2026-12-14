//! The seat a member name is, for `who` and the board (#2771). Display only: nothing here decides a claim, a fence or a
//! refusal; the rule is `domain::seat` and the store's seats table.

use super::*;
use crate::domain::{SeatShown, holder_alive};

impl<S: Store> Gateway<S> {
    /// Fill in the seat each member name is: its kind and holder, and whether the holder was heard from within the
    /// lease. A name with no seat (an ephemeral one) keeps `None`.
    pub(super) fn with_seats(&self, members: &mut [MemberInfo]) -> Result<()> {
        let now = self.now();
        for m in members {
            m.seat = self.store.seat_record(&m.name)?.map(|s| SeatShown {
                live: holder_alive(&s, now),
                kind: s.kind,
                holder: s.holder,
            });
        }
        Ok(())
    }
}

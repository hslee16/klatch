//! Which `decision:` asks of a room still wait on the user (#3253).

use super::*;
use crate::domain::{Message, decisions_waiting};

impl<S: Store> Gateway<S> {
    /// The decision asks with no record of the user's own answer, not closed, and not answered by a member that
    /// claimed them. One another member answered is no longer open and still waits.
    pub(super) fn waiting_on_user(&self, room: &str) -> Result<Vec<Message>> {
        let asks = self
            .store
            .words(room, &["seeking: decision:", "seeking:decision:"])?;
        if asks.is_empty() {
            return Ok(asks);
        }
        let words = self
            .store
            .words(room, &["answer to #", "closed #", "reopen #"])?;
        Ok(decisions_waiting(
            asks,
            &words,
            &self.store.ask_claimants(room)?,
        ))
    }
}

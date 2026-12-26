//! Which open `decision:` asks of a room still wait on the user (#3253).

use super::*;
use crate::domain::{OpenAsk, is_decision_ask, user_decided};

impl<S: Store> Gateway<S> {
    /// The open decision asks among `asks` with no record of the user's own answer. A member's answer does not count.
    pub(super) fn waiting_on_user(&self, room: &str, asks: &[OpenAsk]) -> Result<Vec<i64>> {
        let mut open: Vec<i64> = asks
            .iter()
            .filter(|a| is_decision_ask(&a.text))
            .map(|a| a.seq)
            .collect();
        if !open.is_empty() {
            let decided = user_decided(&self.store.words(room, &["answer to #"])?);
            open.retain(|n| !decided.contains(n));
        }
        Ok(open)
    }
}

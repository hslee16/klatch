//! Waiting on a part (#3069): what one look at the board says about the part a member is blocked on. The member's
//! command looks again on a timer inside the binary, so the agent never writes a `sleep` loop of its own.

use super::goals::{Goal, PartState};

/// What one look shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PartStep {
    /// The part is done, or its goal finished: the wait is over.
    Done,
    /// Somebody held the part and nobody does now, and it is not done: released, or the claim lapsed.
    Freed(String),
    /// Nothing to report yet: the part's state now.
    Waiting(PartState),
    /// No open goal has a part with this number and none ever did in the looks so far.
    Unknown,
}

/// What the looks so far remember: whether the part was seen, and who held it last.
#[derive(Debug, Default)]
pub struct PartWatch {
    seen: bool,
    holder: Option<String>,
}

impl PartWatch {
    /// One look at the board's goals for `part`.
    pub fn look(&mut self, goals: &[Goal], part: i64) -> PartStep {
        let found = goals
            .iter()
            .flat_map(|g| g.parts.iter())
            .find(|p| p.seq == part);
        let Some(p) = found else {
            // a goal whose parts are all done leaves the board: a part seen before and gone now is done
            return if self.seen {
                PartStep::Done
            } else {
                PartStep::Unknown
            };
        };
        self.seen = true;
        match &p.state {
            PartState::Done => PartStep::Done,
            PartState::Held(who) => {
                self.holder = Some(who.clone());
                PartStep::Waiting(p.state.clone())
            }
            PartState::Open | PartState::Blocked(_) => match self.holder.take() {
                Some(who) => PartStep::Freed(who),
                None => PartStep::Waiting(p.state.clone()),
            },
        }
    }
}

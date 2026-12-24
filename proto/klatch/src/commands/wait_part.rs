//! `klatch wait-part ROOM PART` (#3069): wait for the part a member is blocked on, with one command and no `sleep` loop
//! of the member's own. It looks at the board once a second inside the binary and returns the moment the part is done,
//! or was held and is free again (released, or its claim lapsed because the holder is gone), or the timeout ends.

use super::*;
use klatch::domain::{PartState, PartStep, PartWatch};
use std::time::{Duration, Instant};

/// How often the board is looked at.
const LOOK_EVERY: Duration = Duration::from_secs(1);

pub(super) fn run(ctx: &Ctx, room: &str, part: i64, timeout: u64) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(timeout.min(super::wait::MAX_WAIT_SECONDS));
    let mut watch = PartWatch::default();
    loop {
        let goals = ctx.t.board(room)?.goals;
        let state = match watch.look(&goals, part) {
            PartStep::Done => {
                println!("part #{part} is done");
                return Ok(());
            }
            PartStep::Freed(who) => {
                println!(
                    "part #{part} is not done and nobody holds it now: {} held it and released it or its claim lapsed",
                    klatch::domain::flat(&who)
                );
                return Ok(());
            }
            PartStep::Unknown => bail!(
                "no open goal in this room has a part with that number; `klatch board` lists the parts"
            ),
            PartStep::Waiting(state) => state,
        };
        if Instant::now() >= deadline {
            let now = match state {
                PartState::Held(who) => format!("held by {}", klatch::domain::flat(&who)),
                PartState::Blocked(a) => format!("blocked by #{a}"),
                _ => "open and nobody holds it".to_string(),
            };
            println!("no change before the timeout: part #{part} is {now}");
            return Ok(());
        }
        std::thread::sleep(LOOK_EVERY.min(deadline.saturating_duration_since(Instant::now())));
    }
}

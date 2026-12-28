//! A room creator's settings: `klatch facts-first ROOM on|off` (#3057) and `klatch pr-cap ROOM N|off` (#3062).

use super::*;
use klatch::domain::Error;

pub(super) fn facts_first(t: &dyn Transport, room: &str, state: &str) -> Result<()> {
    let on = state == "on";
    t.set_room_facts_first(room, on)?;
    let now = if on { "facts first" } else { "the usual way" };
    println!("{room} is now briefed {now} (audited)");
    Ok(())
}

pub(super) fn pr_cap(t: &dyn Transport, room: &str, cap: &str) -> Result<()> {
    let cap = match cap {
        "off" => None,
        n => Some(
            n.parse::<usize>()
                .map_err(|_| Error::Invalid("the cap is 1 or more, or off".into()))?,
        ),
    };
    t.set_room_pr_cap(room, cap)?;
    match cap {
        Some(n) => println!("{room} now holds at most {n} open PRs (audited)"),
        None => println!("{room} has no cap on open PRs (audited)"),
    }
    Ok(())
}

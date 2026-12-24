//! `klatch lease-grace ROOM SECS|off` (#3187): the creator of a room sets how long a gone holder's claims linger there.

use super::*;

pub(super) fn run(t: &dyn Transport, room: &str, secs: &str) -> Result<()> {
    let secs = match secs.trim() {
        "off" => None,
        s => Some(
            s.parse::<i64>()
                .map_err(|_| anyhow::anyhow!("give SECS (for example 60), or off"))?,
        ),
    };
    t.set_room_lease_grace(room, secs)?;
    match secs {
        Some(s) => {
            println!("a gone holder's claims in {room} now lapse {s} seconds after (audited)")
        }
        None => println!("the lease grace of {room} is back to its default (audited)"),
    }
    Ok(())
}

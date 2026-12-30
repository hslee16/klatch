//! `klatch wake --addressed` (#3078): like `wake`, but only mail addressed to the member ends it: a DM, a mention, or an
//! ask routed to it. The Pi and omp extension runs it while its session is idle and starts a turn when it exits 2. Other
//! mail is left unread and unmarked, so the next prompt shows it.

use super::wait::{WAKE_POLL, wake_lock, wake_pointer};
use super::*;

/// The first room with unread mail addressed to `me`, with what the pointer needs.
fn first_addressed_room(t: &dyn Transport, me: &str) -> Result<Option<(String, usize, i64)>> {
    for room in t.rooms()? {
        // one room that cannot be read never ends the watch of the others
        let Ok((unread, newest)) = t.wake_summary(&room) else {
            continue;
        };
        if unread == 0 {
            continue;
        }
        let why = t.wake_why(&room).unwrap_or_default();
        // unread with no message behind it is an ask or question escalated to the member after it was posted (#1407)
        let escalated = why.is_empty() && why.from.is_empty();
        if klatch::domain::dm_peer_in_room(me, &room).is_some()
            || why.mentions > 0
            || !why.routed.is_empty()
            || escalated
        {
            return Ok(Some((room, unread, newest)));
        }
    }
    Ok(None)
}

/// Watches until the process that started it is gone (`timeout` 0) or for `timeout` seconds.
pub(super) fn run(t: &dyn Transport, (me, timeout): (&str, u64)) -> Result<()> {
    let parent = std::os::unix::process::parent_id();
    let deadline = (timeout > 0).then(|| Instant::now() + Duration::from_secs(timeout));
    // Only the newest watcher of a member stays, as for `wake`.
    let lock = wake_lock(me)?;
    while lock.is_mine() && std::os::unix::process::parent_id() == parent {
        let _ = t.retry_due();
        if let Some((room, unread, newest)) = first_addressed_room(t, me)? {
            eprintln!("{}", wake_pointer(t, me, (&room, unread, newest))?);
            std::process::exit(2);
        }
        if deadline.is_some_and(|d| Instant::now() >= d) {
            break;
        }
        std::thread::sleep(WAKE_POLL);
    }
    Ok(())
}

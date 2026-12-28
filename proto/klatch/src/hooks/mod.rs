//! What a harness hook says, rendered from a [`Transport`]: shared by the `klatch hook` command, which holds the store,
//! and the daemon's `hook` method, which holds it for a keyless worker (#2853).

mod briefing;
mod digest_cost;
mod owed;
mod served;
mod start;

pub use briefing::start_source;
pub use digest_cost::{digest_text, session_level};
pub use owed::owed_lines;
pub(crate) use served::{Event, serve};
pub use start::{SCOPE_MISMATCH_LINE, session_start};

use crate::domain::{Result, StartSource};
use crate::gateway::Transport;

/// The room every session joins at session start unless told not to.
pub const DEFAULT_ROOM: &str = "lobby";

/// What a session start is rendered from.
pub struct SessionStart<'a> {
    pub t: &'a dyn Transport,
    pub me: &'a str,
    /// Display only.
    pub now: i64,
    /// The source the harness named in the hook input.
    pub source: Option<StartSource>,
    /// A room whose board is shown without joining it (`--board`).
    pub board: Option<&'a str>,
    pub no_join: bool,
    /// The command the convention tells the model to run, asked for only when the convention is printed.
    pub bin: &'a dyn Fn() -> std::io::Result<String>,
    /// How the lobby is joined: the caller judges the join by the harness it verified.
    pub join: &'a dyn Fn(&str) -> Result<()>,
}

/// What a session that ends does in the rooms: its claims are freed, it is marked done in every room it joined, so it
/// leaves the board at once instead of aging out (DESIGN section 25.13), and its credential ends.
pub fn end_session(t: &dyn Transport) -> Result<()> {
    // Only the rooms are needed: a digest would mark unread messages as shown, and a resumed session would never
    // be shown them (#30).
    // a member that has ended cannot be working: free what it held (#277). First, so a credential that idled out
    // before the hook (which refuses `rooms`, #835) still frees the claims.
    let _ = t.release_all();
    let rooms = t.rooms()?;
    for room in &rooms {
        let _ = t.set_status(room, crate::domain::SESSION_END_STATUS);
    }
    let _ = t.record_hook_run("SessionEnd", 0);
    // a worker that holds a credential loses it with its session (a launcher can issue another)
    let _ = t.end_credential();
    Ok(())
}

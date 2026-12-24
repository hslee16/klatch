//! `klatch wake --inbox` (#3168): wake an idle interactive Claude Code session through its own inbox socket.
//!
//! The asyncRewake watcher of `klatch wake` dies after its hook timeout (3500 s), so a session idle for an hour is deaf
//! (#2777, reproduced in the lab of #3167). A plain async hook has no timeout, and Claude Code lets a hook post into its own
//! session's inbox: an idle session then starts a turn. This watcher is that hook's command. It watches the member's rooms
//! like `wake`, writes the same content-free pointer (never the message text: mail is data) as one user message into the
//! socket, and keeps watching; it moves no read cursor except the wake cursor, so the same mail never wakes twice. It ends
//! when it is no longer the member's newest watcher or when the process that started it (the session) is gone.

use super::wait::{WAKE_POLL, first_unread_room, wake_lock, wake_pointer};
use super::*;
use std::io::Write as _;
use std::os::unix::net::UnixStream;

const SOCKET_VAR: &str = "CLAUDE_CODE_MESSAGING_SOCKET";
const TOKEN_VAR: &str = "CLAUDE_CODE_MESSAGING_TOKEN";

/// `klatch wake`: the asyncRewake watcher, or with `--inbox` this one. Watches until the session is gone (`timeout` 0) or for
/// `timeout` seconds.
pub(super) fn run(t: &dyn Transport, (me, timeout): (&str, u64), inbox: bool) -> Result<()> {
    if !inbox {
        return super::wait::wake(t, (me, timeout));
    }
    let socket = std::env::var(SOCKET_VAR).map_err(|_| {
        anyhow::anyhow!(
            "klatch wake --inbox: {SOCKET_VAR} is not set; it is the session's own inbox (Claude Code 2.1.224 or later, started from one of its hooks)"
        )
    })?;
    let token = std::env::var(TOKEN_VAR).ok().filter(|t| !t.is_empty());
    let parent = std::os::unix::process::parent_id();
    let deadline = (timeout > 0).then(|| Instant::now() + Duration::from_secs(timeout));
    // Only the newest watcher of a member stays, as for `wake`.
    let lock = wake_lock(me)?;
    loop {
        if !lock.is_mine() || std::os::unix::process::parent_id() != parent {
            return Ok(());
        }
        let _ = t.retry_due();
        if let Some((room, unread, newest)) = first_unread_room(t)? {
            let pointer = wake_pointer(t, me, (&room, unread, newest))?;
            match post(&socket, token.as_deref(), &pointer) {
                Ok(()) => {}
                // the socket is gone: the session ended
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
                    ) =>
                {
                    return Ok(());
                }
                Err(e) => {
                    eprintln!("klatch wake --inbox: could not write to the session inbox: {e}")
                }
            }
        }
        if deadline.is_some_and(|d| Instant::now() >= d) {
            return Ok(());
        }
        std::thread::sleep(WAKE_POLL);
    }
}

/// One connection: the auth line when there is a token, then the message as a user turn. The shape is the one in the help
/// text of the Claude Code binary (the `socat` example); only the auth line is in its documentation.
fn post(socket: &str, token: Option<&str>, text: &str) -> std::io::Result<()> {
    let mut s = UnixStream::connect(socket)?;
    s.set_write_timeout(Some(Duration::from_secs(5)))?;
    let json = |v: &str| serde_json::to_string(v).unwrap_or_default();
    if let Some(token) = token {
        writeln!(s, r#"{{"type":"auth","token":{}}}"#, json(token))?;
    }
    writeln!(
        s,
        r#"{{"type":"user","message":{{"role":"user","content":{}}}}}"#,
        json(text)
    )
}

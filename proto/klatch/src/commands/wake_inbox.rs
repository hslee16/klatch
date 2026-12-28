//! `klatch wake --inbox` (#3168): wake an idle interactive Claude Code session through its own inbox socket.
//!
//! The asyncRewake watcher of `klatch wake` dies after its hook timeout (3500 s), so a session idle for an hour is deaf
//! (#2777, reproduced in the lab of #3167). A plain async hook has no timeout, and Claude Code lets a hook post into its own
//! session's inbox: an idle session then starts a turn. This watcher is that hook's command. It watches the member's rooms
//! like `wake`, writes the same content-free pointer (never the message text: mail is data) as one user message into the
//! socket, and keeps watching; it moves no read cursor except the wake cursor, so the same mail never wakes twice. It ends
//! when it is no longer the member's newest watcher or when the process that started it (the session) is gone.

use super::wait::{WAKE_POLL, unread_rooms, wake_lock, wake_pointer};
use super::*;
use std::io::Write as _;
use std::os::unix::net::UnixStream;

const SOCKET_VAR: &str = "CLAUDE_CODE_MESSAGING_SOCKET";
const TOKEN_VAR: &str = "CLAUDE_CODE_MESSAGING_TOKEN";

/// `klatch wake`: the asyncRewake watcher, with `--addressed` the one of `wake_addressed`, or with `--inbox` this one.
/// Watches until the session is gone (`timeout` 0) or for `timeout` seconds.
pub(super) fn run(t: &dyn Transport, me: &str, wake: WaitCmd) -> Result<()> {
    let WaitCmd::Wake {
        timeout,
        inbox,
        addressed,
    } = wake
    else {
        bail!("not a wake command");
    };
    if addressed {
        return super::wake_addressed::run(t, (me, timeout));
    }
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
    watch(Watch {
        alive: &|| {
            lock.is_mine()
                && std::os::unix::process::parent_id() == parent
                && deadline.is_none_or(|d| Instant::now() < d)
        },
        step: &mut || {
            let _ = t.retry_due();
            pointers(t, me)
        },
        post: &mut |pointer| post(&socket, token.as_deref(), pointer),
        say: &mut |line| eprintln!("{line}"),
        sleep: &mut std::thread::sleep,
    });
    Ok(())
}

/// One text for every room with unread mail, a line each, so mail waiting in several rooms is one wake (#3399): each wake
/// is a model turn, and after a long idle it may read the whole context again. A room whose pointer fails after another
/// was made is left for the next look, because the ones already made are marked and would be lost.
fn pointers(t: &dyn Transport, me: &str) -> Result<Option<String>> {
    let mut lines: Vec<String> = Vec::new();
    for (room, unread, newest) in unread_rooms(t)? {
        match wake_pointer(t, me, (&room, unread, newest)) {
            Ok(line) => lines.push(line),
            Err(e) if lines.is_empty() => return Err(e),
            Err(_) => break,
        }
    }
    Ok((!lines.is_empty()).then(|| lines.join("\n")))
}

/// The longest wait between two tries while the transport keeps failing.
const MAX_BACK_OFF: Duration = Duration::from_secs(60);

/// What the watch loop needs, apart from the loop, so that a failing transport can be tested.
struct Watch<'a> {
    alive: &'a dyn Fn() -> bool,
    step: &'a mut dyn FnMut() -> Result<Option<String>>,
    post: &'a mut dyn FnMut(&str) -> std::io::Result<()>,
    say: &'a mut dyn FnMut(String),
    sleep: &'a mut dyn FnMut(Duration),
}

/// Watch until the session is gone. The watcher is started once per session and nothing restarts it, so a transport error
/// does not end it (#3287): it says so once, backs off and tries again.
fn watch(w: Watch) {
    let mut wait = WAKE_POLL;
    let mut said = String::new();
    // the first try happens even with no time left, so a `--timeout` run looks at least once
    loop {
        match (w.step)() {
            Ok(pointer) => {
                wait = WAKE_POLL;
                said.clear();
                if let Some(pointer) = pointer {
                    match (w.post)(&pointer) {
                        Ok(()) => {}
                        // the socket is gone: the session ended
                        Err(e)
                            if matches!(
                                e.kind(),
                                std::io::ErrorKind::NotFound
                                    | std::io::ErrorKind::ConnectionRefused
                            ) =>
                        {
                            return;
                        }
                        Err(e) => (w.say)(format!(
                            "klatch wake --inbox: could not write to the session inbox: {e}"
                        )),
                    }
                }
            }
            Err(e) => {
                wait = (wait * 2).min(MAX_BACK_OFF);
                let line = format!("klatch wake --inbox: {e}");
                if line != said {
                    (w.say)(line.clone());
                    said = line;
                }
            }
        }
        if !(w.alive)() {
            return;
        }
        (w.sleep)(wait);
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

#[cfg(test)]
mod tests {
    use super::*;

    /// One transport error must not end the watcher (#3287): it is started once per session and nothing restarts it.
    #[test]
    fn an_error_is_said_once_backed_off_and_the_watcher_keeps_watching() {
        let mut steps = vec![
            Ok(Some("second".to_string())),
            Err(anyhow::anyhow!("store busy")),
            Err(anyhow::anyhow!("store busy")),
            Ok(Some("first".to_string())),
        ];
        let left = std::cell::Cell::new(steps.len());
        let (mut posted, mut slept, mut said) = (Vec::new(), Vec::new(), Vec::new());
        watch(Watch {
            alive: &|| left.get() > 0,
            step: &mut || {
                left.set(left.get() - 1);
                steps.pop().expect("watched past the end")
            },
            post: &mut |p| {
                posted.push(p.to_string());
                Ok(())
            },
            say: &mut |l| said.push(l),
            sleep: &mut |d| slept.push(d),
        });
        assert_eq!(posted, ["first", "second"]);
        assert_eq!(said, ["klatch wake --inbox: store busy"]);
        assert_eq!(slept, [WAKE_POLL, WAKE_POLL * 2, WAKE_POLL * 4]);
    }

    #[test]
    fn the_back_off_stops_growing() {
        let mut n = 40;
        let left = std::cell::Cell::new(n);
        let mut longest = Duration::ZERO;
        watch(Watch {
            alive: &|| left.get() > 0,
            step: &mut || {
                n -= 1;
                left.set(n);
                Err(anyhow::anyhow!("down"))
            },
            post: &mut |_| Ok(()),
            say: &mut |_| {},
            sleep: &mut |d| longest = longest.max(d),
        });
        assert_eq!(longest, MAX_BACK_OFF);
    }

    #[test]
    fn a_socket_that_is_gone_ends_the_watcher() {
        let mut calls = 0;
        watch(Watch {
            alive: &|| true,
            step: &mut || {
                calls += 1;
                Ok(Some("p".into()))
            },
            post: &mut |_| Err(std::io::ErrorKind::ConnectionRefused.into()),
            say: &mut |_| {},
            sleep: &mut |_| {},
        });
        assert_eq!(calls, 1);
    }
}

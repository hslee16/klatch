//! A session launched to load the klatch channel that has no klatch channel server is told so once (#3214).
//!
//! Claude Code ignores `--dangerously-load-development-channels server:klatch` without a word when the project has no
//! `klatch` MCP entry, so the agent waits for a push that cannot come. `klatch doctor` names such a session for the
//! owner (#3213); this is the session's side: one line in the hook output the agent already reads, at its first
//! `UserPromptSubmit` or `PostToolUse` (not at `SessionStart`, when the server is still starting). It reads the process
//! table only; it never runs `claude mcp get` (that spawns the server) and never reads `~/.claude.json`.

use std::path::{Path, PathBuf};

/// The line for `event`, when this session was launched to load the klatch channel and runs no klatch channel server and
/// has not been told yet. Silent on anything unreadable: no session found, no process table, no place for the marker.
pub(super) fn once(event: &str) -> Option<String> {
    if !is_due(event) {
        return None;
    }
    let found = klatch::member::discover_session().ok()?;
    let table = klatch::harness::channel_flag::read_table()?;
    notice(event, &found.session_id, found.pid, &table, &marker_dir()?)
}

/// The decision, with every input given: due event, the session's harness process launched to load the klatch channel with
/// no channel server below it, and not told before.
fn notice(event: &str, session_id: &str, pid: u32, table: &str, dir: &Path) -> Option<String> {
    if !is_due(event) {
        return None;
    }
    if klatch::harness::channel_flag::flagged_without_server(table, &[pid]).is_empty() {
        return None;
    }
    let key = marker_key(session_id, pid)?;
    first_time(dir, &key).then(line)
}

/// The events that carry the line: the first prompt or tool result after the session started.
pub(super) fn is_due(event: &str) -> bool {
    matches!(event, "UserPromptSubmit" | "PostToolUse")
}

/// The line the session reads.
pub(super) fn line() -> String {
    "[klatch] this session was launched to load the klatch channel, but Claude Code started no klatch channel server (the \
     project has no klatch MCP entry, or the server exited), so a message reaches you only in hook output at your next \
     prompt or tool call, and by the wake hook if it is installed. To get the channel: run `klatch init --channel` in this \
     project and restart the session (or /mcp reconnect if the entry exists)."
        .to_string()
}

/// Where the once-a-session markers live: `$XDG_STATE_HOME/klatch/notices`, else `$HOME/.local/state/klatch/notices`,
/// never a relative path (the working directory of a hook is a repository).
fn marker_dir() -> Option<PathBuf> {
    let absolute = |v: std::ffi::OsString| Some(PathBuf::from(v)).filter(|p| p.is_absolute());
    let base = std::env::var_os("XDG_STATE_HOME")
        .and_then(absolute)
        .or_else(|| {
            std::env::var_os("HOME")
                .and_then(absolute)
                .map(|h| h.join(".local/state"))
        })?;
    Some(base.join("klatch").join("notices"))
}

/// Whether this is the first time `key` is asked in `dir`: the marker is created exclusively, so two hooks racing
/// give one `true`. `false` when the directory cannot be made or written, so a broken state directory is silent and
/// never a line on every prompt. Markers older than a week are removed on the way (best effort).
pub(super) fn first_time(dir: &Path, key: &str) -> bool {
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    if std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .is_err()
    {
        return false;
    }
    let made = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(dir.join(key))
        .is_ok();
    if made {
        prune(dir);
    }
    made
}

/// Remove the markers a week old or older, so the directory does not grow with every session.
fn prune(dir: &Path) {
    let week = std::time::Duration::from_secs(7 * 24 * 3600);
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let old = e
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age >= week);
        if old {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// The marker name of a session: the session id and the pid of its harness process, only when the id is a plain
/// component (no path separator), so a hostile id cannot leave the directory.
pub(super) fn marker_key(session_id: &str, pid: u32) -> Option<String> {
    let plain = !session_id.is_empty()
        && session_id != "."
        && session_id != ".."
        && !session_id.contains(['/', '\\', '\0']);
    plain.then(|| format!("{session_id}-{pid}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::test_dir::TestDir;

    /// A directory that does not exist yet inside a scratch one: the marker directory is made on first use.
    fn dir(name: &str) -> (TestDir, PathBuf) {
        let scratch = TestDir::new(name);
        let d = scratch.join("notices");
        (scratch, d)
    }

    #[test]
    fn only_the_prompt_and_the_tool_result_carry_the_line() {
        assert!(is_due("UserPromptSubmit"));
        assert!(is_due("PostToolUse"));
        for other in [
            "SessionStart",
            "PreToolUse",
            "Stop",
            "SessionEnd",
            "SubagentStop",
        ] {
            assert!(!is_due(other), "{other}");
        }
    }

    #[test]
    fn the_line_says_what_is_missing_what_reaches_the_session_and_the_fix() {
        let l = line();
        assert!(l.starts_with("[klatch]"), "{l}");
        assert!(l.contains("no klatch channel server"), "{l}");
        assert!(l.contains("next prompt or tool call"), "{l}");
        assert!(l.contains("klatch init --channel"), "{l}");
        assert!(l.contains("restart"), "{l}");
        assert!(!l.contains('\u{2014}'), "no em dash: {l}");
        assert!(!l.contains('\n'), "one line: {l}");
    }

    const FLAGGED: &str = "claude --dangerously-load-development-channels server:klatch";

    #[test]
    fn a_flagged_session_with_no_channel_server_is_told_once() {
        let (_scratch, d) = dir("told");
        let table = format!("10 1 {FLAGGED}\n");
        let first = notice("UserPromptSubmit", "sess-1", 10, &table, &d);
        assert!(first.is_some_and(|l| l.contains("no klatch channel server")));
        assert_eq!(notice("PostToolUse", "sess-1", 10, &table, &d), None);
        assert_eq!(notice("UserPromptSubmit", "sess-1", 10, &table, &d), None);
    }

    #[test]
    fn a_session_with_its_channel_server_is_never_told() {
        let (_scratch, d) = dir("served");
        let table = format!("10 1 {FLAGGED}\n11 10 /opt/homebrew/bin/klatch-server channel\n");
        assert_eq!(notice("UserPromptSubmit", "sess-1", 10, &table, &d), None);
        assert!(!d.exists(), "nothing is written when nothing is said");
    }

    #[test]
    fn a_session_launched_without_the_flag_is_never_told() {
        let (_scratch, d) = dir("plain");
        let table = "10 1 claude --resume x\n";
        assert_eq!(notice("UserPromptSubmit", "sess-1", 10, table, &d), None);
    }

    #[test]
    fn a_session_start_is_not_told_and_does_not_use_up_the_one_time() {
        let (_scratch, d) = dir("start");
        let table = format!("10 1 {FLAGGED}\n");
        assert_eq!(notice("SessionStart", "sess-1", 10, &table, &d), None);
        assert!(notice("UserPromptSubmit", "sess-1", 10, &table, &d).is_some());
    }

    #[test]
    fn the_first_ask_is_true_and_every_later_one_false() {
        let (_scratch, d) = dir("once");
        assert!(first_time(&d, "a-1"));
        assert!(!first_time(&d, "a-1"));
        assert!(!first_time(&d, "a-1"));
        assert!(
            first_time(&d, "b-2"),
            "another session is its own first time"
        );
    }

    #[test]
    #[cfg(unix)]
    fn the_directory_is_private_to_the_user() {
        use std::os::unix::fs::PermissionsExt;
        let (_scratch, d) = dir("mode");
        assert!(first_time(&d, "a-1"));
        let mode = std::fs::metadata(&d).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700, "{mode:o}");
    }

    #[test]
    fn a_directory_that_cannot_be_written_is_silent_not_a_line_on_every_prompt() {
        let (_scratch, d) = dir("blocked");
        std::fs::write(&d, b"a file where the directory should be").unwrap();
        assert!(!first_time(&d.join("sub"), "a-1"));
    }

    #[test]
    fn a_marker_key_is_the_session_and_the_pid_and_never_a_path() {
        assert_eq!(marker_key("sess-1", 42).as_deref(), Some("sess-1-42"));
        for bad in ["", "../x", "a/b", "a\\b", ".", "..", "a\0b"] {
            assert_eq!(marker_key(bad, 42), None, "{bad:?}");
        }
    }
}

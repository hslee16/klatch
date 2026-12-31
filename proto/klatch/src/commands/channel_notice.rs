//! A session launched to load the klatch channel that cannot get one is told so once (#3214, #3402).
//!
//! Claude Code ignores `--dangerously-load-development-channels server:klatch` without a word when the project has no
//! `klatch` MCP entry, so the agent waits for a push that cannot come. `klatch doctor` names such a session for the
//! owner (#3213); this is the session's side: one line in the hook output the agent already reads, at its first
//! `UserPromptSubmit` or `PostToolUse` (not at `SessionStart`, when the server is still starting). `DO_NOT_TRACK` needs
//! no server, so it is said at `SessionStart`. The person sees the line too, as `systemMessage`. It reads the process
//! table only; it never runs `claude mcp get` (that spawns the server) and never reads `~/.claude.json`.

use std::path::Path;

/// The line for `event`, when this session was launched to load the klatch channel and either `DO_NOT_TRACK` turns
/// channels off (#3402; the hook inherits the harness's environment) or no klatch channel server runs, and it has not
/// been told yet. Silent on anything unreadable: no session found, no process table, no place for the marker.
pub(super) fn once(event: &str, me: &str) -> Option<String> {
    if !is_due(event) && event != "SessionStart" {
        return None;
    }
    let found = klatch::member::discover_session().ok()?;
    let table = klatch::harness::channel_flag::read_table()?;
    let do_not_track = std::env::var_os("DO_NOT_TRACK").map(|v| v.to_string_lossy().into_owned());
    let dir = klatch::harness::channel_flag::notice_dir()?;
    notice(
        event,
        &found.session_id,
        found.pid,
        &table,
        &dir,
        do_not_track.as_deref(),
    )
    .or_else(|| name_notice(event, &found.session_id, found.pid, &table, &dir, me))
}

/// The line, once a session, when its channel server watches another member than `me` (#3499): a rename in the
/// settings leaves the MCP entry's own `KLATCH_NAME` behind, and no message to the new name is pushed.
fn name_notice(
    event: &str,
    session_id: &str,
    pid: u32,
    table: &str,
    dir: &Path,
    me: &str,
) -> Option<String> {
    let watched = klatch::harness::channel_flag::served_name(dir, table, pid)?;
    if !is_due(event) || watched == me || !klatch::domain::valid_name(me) {
        return None;
    }
    let key = marker_key(session_id, pid)?;
    first_time(dir, &format!("{key}-name")).then(|| other_name_line(&watched, me))
}

/// The line for a channel server that watches `watched` while the session acts as `me`. Two numbers of one name are
/// put right by a reconnect; any other difference is in the MCP entry.
fn other_name_line(watched: &str, me: &str) -> String {
    use klatch::domain::numbered_of;
    let fix = if numbered_of(watched, me) || numbered_of(me, watched) {
        "reconnect the klatch server with /mcp".to_string()
    } else {
        format!(
            "in this project run `claude mcp remove klatch`, then `klatch init --channel --name {me}` with the same \
             KLATCH_HOME, and restart the session"
        )
    };
    format!(
        "[klatch] your channel server watches messages for `{watched}`, but this session acts as `{me}`, so a message \
         to `{me}` does not wake it. Tell your user: {fix}."
    )
}

/// The decision, with every input given. With channels turned off the session's start already says so: that needs no
/// server to have started. A missing server is said later, at the first prompt or tool result. Each is said once.
fn notice(
    event: &str,
    session_id: &str,
    pid: u32,
    table: &str,
    dir: &Path,
    do_not_track: Option<&str>,
) -> Option<String> {
    use klatch::harness::channel_flag::{channels_off_by, flagged, flagged_without_server};
    let key = marker_key(session_id, pid)?;
    if (is_due(event) || event == "SessionStart")
        && channels_off_by(do_not_track)
        && flagged(table, pid)
        && first_time(dir, &format!("{key}-dnt"))
    {
        return Some(do_not_track_line());
    }
    if !is_due(event) || flagged_without_server(table, &[pid]).is_empty() {
        return None;
    }
    first_time(dir, &key).then(line)
}

/// The line for a session that asked for the channel with `DO_NOT_TRACK` set.
fn do_not_track_line() -> String {
    "[klatch] this session was launched to load the klatch channel, but DO_NOT_TRACK is set in its environment, so Claude \
     Code offers it no channels and a message does not wake it that way. Tell your user: restart it with DO_NOT_TRACK=0 \
     (or unset)."
        .to_string()
}

/// The events that carry the missing-server line: the first prompt or tool result after the session started.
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
    fn dir(name: &str) -> (TestDir, std::path::PathBuf) {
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
        let first = notice("UserPromptSubmit", "sess-1", 10, &table, &d, None);
        assert!(first.is_some_and(|l| l.contains("no klatch channel server")));
        assert_eq!(notice("PostToolUse", "sess-1", 10, &table, &d, None), None);
        assert_eq!(
            notice("UserPromptSubmit", "sess-1", 10, &table, &d, None),
            None
        );
    }

    #[test]
    fn a_session_with_its_channel_server_is_never_told() {
        let (_scratch, d) = dir("served");
        let table = format!("10 1 {FLAGGED}\n11 10 /opt/homebrew/bin/klatch-server channel\n");
        assert_eq!(
            notice("UserPromptSubmit", "sess-1", 10, &table, &d, None),
            None
        );
        assert!(!d.exists(), "nothing is written when nothing is said");
    }

    #[test]
    fn a_session_launched_without_the_flag_is_never_told() {
        let (_scratch, d) = dir("plain");
        let table = "10 1 claude --resume x\n";
        assert_eq!(
            notice("UserPromptSubmit", "sess-1", 10, table, &d, None),
            None
        );
    }

    #[test]
    fn a_session_start_is_not_told_and_does_not_use_up_the_one_time() {
        let (_scratch, d) = dir("start");
        let table = format!("10 1 {FLAGGED}\n");
        assert_eq!(notice("SessionStart", "sess-1", 10, &table, &d, None), None);
        assert!(notice("UserPromptSubmit", "sess-1", 10, &table, &d, None).is_some());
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

    const SERVED: &str = "11 10 /opt/homebrew/bin/klatch-server channel\n";

    #[test]
    fn a_flagged_session_with_do_not_track_set_is_told_at_session_start() {
        let (_scratch, d) = dir("dnt");
        let table = format!("10 1 {FLAGGED}\n{SERVED}");
        let first = notice("SessionStart", "sess-1", 10, &table, &d, Some("1"));
        let line = first.expect("told although the server runs");
        assert!(line.starts_with("[klatch]"), "{line}");
        assert!(line.contains("DO_NOT_TRACK=0"), "{line}");
        assert!(line.contains("restart"), "{line}");
        assert!(!line.contains('\n') && !line.contains('\u{2014}'), "{line}");
        assert_eq!(
            notice("UserPromptSubmit", "sess-1", 10, &table, &d, Some("1")),
            None
        );
    }

    #[test]
    fn do_not_track_without_the_flag_or_set_to_zero_says_nothing() {
        let (_scratch, d) = dir("dnt-quiet");
        let plain = "10 1 claude --resume x\n";
        assert_eq!(
            notice("SessionStart", "sess-1", 10, plain, &d, Some("1")),
            None
        );
        let table = format!("10 1 {FLAGGED}\n{SERVED}");
        for off in [None, Some(""), Some("0")] {
            assert_eq!(
                notice("UserPromptSubmit", "sess-1", 10, &table, &d, off),
                None
            );
        }
    }

    #[test]
    fn the_do_not_track_line_does_not_use_up_the_missing_server_line() {
        let (_scratch, d) = dir("both");
        let table = format!("10 1 {FLAGGED}\n");
        assert!(notice("SessionStart", "sess-1", 10, &table, &d, Some("1")).is_some());
        let later = notice("UserPromptSubmit", "sess-1", 10, &table, &d, Some("1"));
        assert!(later.is_some_and(|l| l.contains("no klatch channel server")));
    }

    #[test]
    fn a_channel_server_watching_another_name_is_told_once() {
        use klatch::harness::channel_flag::record_served;
        let (_scratch, d) = dir("other-name");
        let table = format!("10 1 {FLAGGED}\n{SERVED}");
        let say = |event, me| name_notice(event, "sess-1", 10, &table, &d, me);
        assert_eq!(say("UserPromptSubmit", "localrig2"), None, "no record");
        record_served(&d, 10, 11, "localrig").unwrap();
        assert_eq!(say("UserPromptSubmit", "localrig"), None, "the same name");
        assert_eq!(
            say("SessionStart", "localrig2"),
            None,
            "the server may be starting"
        );
        let l = say("UserPromptSubmit", "localrig2").expect("told");
        assert!(
            l.contains("for `localrig`") && l.contains("--name localrig2"),
            "{l}"
        );
        assert!(
            l.contains("claude mcp remove klatch") && l.contains("KLATCH_HOME"),
            "{l}"
        );
        assert!(!l.contains('\n') && !l.contains('\u{2014}'), "{l}");
        assert_eq!(say("PostToolUse", "localrig2"), None, "once");
    }

    #[test]
    fn another_number_of_the_same_name_is_put_right_by_a_reconnect() {
        let l = other_name_line("proj", "proj-2");
        assert!(l.contains("/mcp") && !l.contains("mcp remove"), "{l}");
    }
}

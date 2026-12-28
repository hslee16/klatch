//! Which live sessions were launched to load the klatch channel but run no klatch channel server (#3213).
//!
//! Claude Code ignores `--dangerously-load-development-channels server:klatch` without a word when the project has no
//! `klatch` MCP entry, so such a session runs on its wake hook alone. The launch flag is in the harness process's
//! arguments and a running channel is a `klatch-server channel` child of it; both are in one read of the process table
//! with the command column. Nothing here runs `claude`, reads `~/.claude.json` or prints a command line: only pids come
//! back.

use std::collections::HashSet;

/// The launch flag that asks Claude Code to load a development channel.
const FLAG: &str = "--dangerously-load-development-channels";

/// The channel the flag must name for it to be klatch's.
const SERVER: &str = "server:klatch";

/// One row of `ps -A -o pid=,ppid=,command=`: the pid, the parent pid and the arguments split on whitespace.
struct Row<'a> {
    pid: u32,
    ppid: u32,
    args: Vec<&'a str>,
}

fn rows(table: &str) -> Vec<Row<'_>> {
    table
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let pid = words.next()?.parse().ok()?;
            let ppid = words.next()?.parse().ok()?;
            Some(Row {
                pid,
                ppid,
                args: words.collect(),
            })
        })
        .collect()
}

/// The pids among `sessions` that carry the klatch channel flag and have no `klatch-server channel` child.
pub fn flagged_without_server(table: &str, sessions: &[u32]) -> Vec<u32> {
    let rows = rows(table);
    let with_server: HashSet<u32> = rows
        .iter()
        .filter(|r| is_channel_server(&r.args))
        .map(|r| r.ppid)
        .collect();
    sessions
        .iter()
        .copied()
        .filter(|pid| {
            rows.iter()
                .any(|r| r.pid == *pid && names_klatch_channel(&r.args))
                && !with_server.contains(pid)
        })
        .collect()
}

/// Whether the session `pid` was launched to load the klatch channel, whatever runs below it (#3402).
pub fn flagged(table: &str, pid: u32) -> bool {
    rows(table)
        .iter()
        .any(|r| r.pid == pid && names_klatch_channel(&r.args))
}

/// Whether this value of `DO_NOT_TRACK` makes Claude Code report "Channels are not currently available" (#2784, seen in
/// the #3167 lab): any value but unset, empty or `0`.
pub fn channels_off_by(value: Option<&str>) -> bool {
    value.is_some_and(|v| !v.is_empty() && v != "0")
}

/// Whether the session `pid` has the klatch channel: launched with the flag and running its server (#3251).
pub fn has_channel(table: &str, pid: u32) -> bool {
    let rows = rows(table);
    rows.iter()
        .any(|r| r.pid == pid && names_klatch_channel(&r.args))
        && rows
            .iter()
            .any(|r| r.ppid == pid && is_channel_server(&r.args))
}

/// Whether the arguments ask Claude Code to load klatch's development channel.
fn names_klatch_channel(args: &[&str]) -> bool {
    args.contains(&FLAG) && args.contains(&SERVER)
}

/// Whether the arguments are `klatch-server channel`, however the program is spelled.
fn is_channel_server(args: &[&str]) -> bool {
    let program = args.first().and_then(|p| p.rsplit('/').next());
    program == Some("klatch-server") && args.get(1) == Some(&"channel")
}

/// One read of the process table with the arguments (`ps` at a fixed absolute path, bounded in time and size, like every
/// other read of the table); `None` when it cannot be read. The text holds other programs' arguments: it is parsed here
/// and never shown.
pub fn read_table() -> Option<String> {
    let ps = crate::harness::ps_snapshot::fixed_ps_in(&crate::harness::ps_snapshot::PS_CANDIDATES)?;
    crate::harness::ps_snapshot::run_ps(
        &ps,
        &[],
        &["-A", "-o", "pid=,ppid=,command="],
        crate::harness::ps_snapshot::LIMITS,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const FLAGGED: &str = "claude --dangerously-load-development-channels server:klatch";

    fn table(rows: &[(u32, u32, &str)]) -> String {
        rows.iter()
            .map(|(pid, ppid, cmd)| format!("{pid:>6} {ppid:>6} {cmd}\n"))
            .collect()
    }

    #[test]
    fn a_flagged_session_with_no_channel_server_is_named() {
        let t = table(&[(10, 1, FLAGGED), (11, 10, "/opt/homebrew/bin/klatch wake")]);
        assert_eq!(flagged_without_server(&t, &[10]), vec![10]);
    }

    #[test]
    fn a_flagged_session_with_a_channel_server_child_is_fine() {
        let t = table(&[
            (10, 1, FLAGGED),
            (11, 10, "/opt/homebrew/bin/klatch-server channel"),
        ]);
        assert!(flagged_without_server(&t, &[10]).is_empty());
    }

    #[test]
    fn a_session_launched_without_the_flag_is_not_named() {
        let t = table(&[(10, 1, "claude --resume abc")]);
        assert!(flagged_without_server(&t, &[10]).is_empty());
    }

    #[test]
    fn a_flag_for_some_other_channel_is_not_klatchs() {
        let t = table(&[(
            10,
            1,
            "claude --dangerously-load-development-channels server:other",
        )]);
        assert!(flagged_without_server(&t, &[10]).is_empty());
    }

    #[test]
    fn several_channels_in_one_flag_still_count_when_klatch_is_one() {
        let t = table(&[(
            10,
            1,
            "claude --dangerously-load-development-channels server:other server:klatch",
        )]);
        assert_eq!(flagged_without_server(&t, &[10]), vec![10]);
    }

    #[test]
    fn another_sessions_channel_server_does_not_count_for_this_one() {
        let t = table(&[
            (10, 1, FLAGGED),
            (20, 1, FLAGGED),
            (21, 20, "/opt/homebrew/bin/klatch-server channel"),
        ]);
        assert_eq!(flagged_without_server(&t, &[10, 20]), vec![10]);
    }

    #[test]
    fn a_klatch_server_that_is_not_the_channel_does_not_count() {
        let t = table(&[
            (10, 1, FLAGGED),
            (11, 10, "/opt/homebrew/bin/klatch-server serve"),
        ]);
        assert_eq!(flagged_without_server(&t, &[10]), vec![10]);
    }

    #[test]
    fn a_pid_that_is_not_in_the_table_is_not_named() {
        let t = table(&[(10, 1, FLAGGED)]);
        assert!(flagged_without_server(&t, &[99]).is_empty());
    }

    #[test]
    fn rows_that_do_not_parse_are_skipped() {
        let t = format!("garbage line\n\n{}", table(&[(10, 1, FLAGGED)]));
        assert_eq!(flagged_without_server(&t, &[10]), vec![10]);
    }

    #[test]
    fn a_session_has_the_channel_only_with_both_the_flag_and_the_server() {
        let server = "/usr/local/bin/klatch-server channel";
        let both = table(&[(10, 1, FLAGGED), (11, 10, server)]);
        assert!(has_channel(&both, 10));
        assert!(!has_channel(&table(&[(10, 1, FLAGGED)]), 10));
        assert!(!has_channel(
            &table(&[(10, 1, "claude"), (11, 10, server)]),
            10
        ));
        assert!(!has_channel(&both, 11));
    }
}

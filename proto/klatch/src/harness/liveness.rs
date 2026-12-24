//! Is a registry record about a session that is running now? Record age is not a test: idle sessions go
//! hours without updating. A record is live only if its pid exists, was started when the record says, and is
//! the harness (RESEARCH-NOTES section 17).

use crate::harness::process::{Lookup, ProcessTable};
use crate::harness::record::Record;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Liveness {
    Live,
    /// The record belongs to another machine or pid space, so it cannot be checked here.
    OtherDomain,
    /// No process has that pid.
    Dead,
    /// The pid exists but was started at another time: the pid was reused after the session ended.
    Reused,
    /// The pid is a live process started at the recorded time, but it is not the harness.
    NotHarness,
    /// The process table could not be read (`ps` cannot run), so nothing can be said about the pid. Not dead,
    /// and never live: a caller treats it as unknown (#525).
    Unreadable,
}

pub fn check(rec: &Record, procs: &dyn ProcessTable, domain: &str) -> Liveness {
    check_with(rec, procs, domain, is_claude_code)
}

/// `check` for a harness whose program is told by `is_program` (Codex, #884); `check` is this with Claude Code's.
pub(crate) fn check_with(
    rec: &Record,
    procs: &dyn ProcessTable,
    domain: &str,
    is_program: impl Fn(&str) -> bool,
) -> Liveness {
    if rec.pid_domain != domain {
        return Liveness::OtherDomain;
    }
    let info = match procs.lookup(rec.pid) {
        Lookup::Found(info) => info,
        Lookup::Missing => return Liveness::Dead,
        Lookup::Unreadable => return Liveness::Unreadable,
    };
    // A Linux registry record states its start in clock ticks (`/proc/<pid>/stat`, #171); a macOS one states `ps lstart` text.
    // A record in ticks that this table cannot give ticks for cannot be checked, so it is never live.
    let started = if is_ticks(&rec.proc_start) {
        match procs.start_ticks(rec.pid) {
            Some(ticks) => ticks.to_string() == rec.proc_start,
            None => return Liveness::Unreadable,
        }
    } else {
        info.start_utc == rec.proc_start
    };
    if !started {
        return Liveness::Reused;
    }
    if !is_program(&info.command) {
        return Liveness::NotHarness;
    }
    Liveness::Live
}

fn is_ticks(start: &str) -> bool {
    !start.is_empty() && start.bytes().all(|b| b.is_ascii_digit())
}

/// The name the harness registry gives the pid space of a system (`pidDomain`) when the system has one name for all of it:
/// `darwin` for macOS, else the operating system's own name. A real Claude Code on Linux writes `linux::pid:[<inode>]`, the
/// pid namespace of the process (observed 2026-12-02, Claude Code 2.1.334; see `proc_stat.rs`), which `this_pid_domain` gives
/// on Linux. A different name reads as another machine, which is safe.
pub fn pid_domain_for(os: &'static str) -> &'static str {
    if os == "macos" { "darwin" } else { os }
}

/// The pid domain of this process: `darwin` on macOS, `linux::pid:[<inode>]` on Linux (the bare `linux` when the namespace
/// cannot be read).
pub fn this_pid_domain() -> &'static str {
    static DOMAIN: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    DOMAIN
        .get_or_init(|| {
            if cfg!(target_os = "linux") {
                crate::harness::proc_stat::linux_pid_domain()
            } else {
                pid_domain_for(std::env::consts::OS).to_string()
            }
        })
        .as_str()
}

/// True for the Claude Code program name. A background session (registry kind `bg`) rewrites its process title, so
/// `ps -o comm=` prints `claude bg-spare` or `claude bg-pty-host`: a bare `claude` followed by a space and the
/// title is the harness too (#1313). A path or another program name followed by words is not.
pub fn is_claude_code(command: &str) -> bool {
    command.rsplit('/').next() == Some("claude")
        || command.starts_with("claude ")
        || is_native_versioned_name(command)
}

/// The native installer's binary is `.../claude/versions/<semver>` and `claude` is a link to it. Started by the resolved
/// path, `comm` is the bare version on Linux (no directory) and the full path on macOS. A bare version is accepted as is;
/// with a directory it must sit in `claude/versions` (#797).
fn is_native_versioned_name(command: &str) -> bool {
    let semver = |s: &str| {
        let (core, pre) = s.split_once('-').unwrap_or((s, "x"));
        let parts: Vec<&str> = core.split('.').collect();
        parts.len() == 3
            && parts
                .iter()
                .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
            && !pre.is_empty()
            && !pre.contains(char::is_whitespace)
    };
    match command.rsplit_once('/') {
        None => semver(command),
        Some((dir, name)) => semver(name) && dir.ends_with("/claude/versions"),
    }
}

#[cfg(test)]
pub(crate) mod fake {
    use crate::harness::process::{Lookup, ProcInfo, ProcessTable};
    use std::collections::HashMap;

    /// A made-up process table.
    #[derive(Default)]
    pub struct FakeTable(pub HashMap<u32, ProcInfo>);

    impl FakeTable {
        pub fn with(mut self, (pid, ppid): (u32, u32), start: &str, command: &str) -> Self {
            self.0.insert(
                pid,
                ProcInfo {
                    ppid,
                    start_utc: start.into(),
                    command: command.into(),
                },
            );
            self
        }
    }

    impl ProcessTable for FakeTable {
        fn lookup(&self, pid: u32) -> Lookup {
            self.0
                .get(&pid)
                .cloned()
                .map_or(Lookup::Missing, Lookup::Found)
        }

        fn pids(&self) -> Option<std::collections::HashSet<u32>> {
            Some(self.0.keys().copied().collect())
        }
    }

    /// A table that cannot be read at all (a machine where `ps` cannot run).
    pub struct UnreadableTable;

    impl ProcessTable for UnreadableTable {
        fn lookup(&self, _pid: u32) -> Lookup {
            Lookup::Unreadable
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::FakeTable;
    use super::*;

    fn rec(pid: u32) -> Record {
        Record {
            pid,
            session_id: "s1".into(),
            cwd: "/w".into(),
            name: None,
            proc_start: "Fri Nov 6 03:04:05 2026".into(),
            pid_domain: "darwin".into(),
            program: None,
        }
    }

    const T: &str = "Fri Nov 6 03:04:05 2026";

    #[test]
    fn live_when_alive_started_then_and_is_the_harness() {
        let t = FakeTable::default().with((10, 1), T, "claude");
        assert_eq!(check(&rec(10), &t, "darwin"), Liveness::Live);
    }

    #[test]
    fn a_path_to_the_program_still_counts() {
        let t = FakeTable::default().with((10, 1), T, "/usr/local/bin/claude");
        assert_eq!(check(&rec(10), &t, "darwin"), Liveness::Live);
    }

    #[test]
    fn dead_pid() {
        assert_eq!(
            check(&rec(10), &FakeTable::default(), "darwin"),
            Liveness::Dead
        );
    }

    #[test]
    fn reused_pid_has_a_different_start_time() {
        let t = FakeTable::default().with((10, 1), "Sat Nov 7 09:00:00 2026", "claude");
        assert_eq!(check(&rec(10), &t, "darwin"), Liveness::Reused);
    }

    #[test]
    fn same_pid_and_start_but_a_different_program() {
        let t = FakeTable::default().with((10, 1), T, "vim");
        assert_eq!(check(&rec(10), &t, "darwin"), Liveness::NotHarness);
    }

    #[test]
    fn another_pid_domain_cannot_be_checked() {
        let t = FakeTable::default().with((10, 1), T, "claude");
        assert_eq!(check(&rec(10), &t, "linux"), Liveness::OtherDomain);
    }

    #[test]
    fn the_domain_is_checked_before_the_pid_so_a_foreign_pid_is_never_looked_up() {
        // pid 10 is dead here, but the record is from another domain, so it is not called dead
        assert_eq!(
            check(&rec(10), &FakeTable::default(), "linux"),
            Liveness::OtherDomain
        );
    }

    #[test]
    fn a_table_that_cannot_be_read_is_not_a_dead_session_and_not_a_live_one() {
        // #525: ps that cannot run used to read as every pid missing, so every session was Dead
        let got = check(&rec(10), &super::fake::UnreadableTable, "darwin");
        assert_eq!(got, Liveness::Unreadable);
        assert_ne!(got, Liveness::Dead);
        assert_ne!(got, Liveness::Live, "never an identity");
    }

    #[test]
    fn the_domain_is_still_checked_before_an_unreadable_table() {
        let got = check(&rec(10), &super::fake::UnreadableTable, "linux");
        assert_eq!(got, Liveness::OtherDomain);
    }

    /// A table whose process also has a start time in clock ticks, as `/proc` gives on Linux.
    struct WithTicks(FakeTable, u64);

    impl ProcessTable for WithTicks {
        fn lookup(&self, pid: u32) -> crate::harness::process::Lookup {
            self.0.lookup(pid)
        }
        fn start_ticks(&self, _pid: u32) -> Option<u64> {
            Some(self.1)
        }
    }

    fn linux_rec(pid: u32, start: &str) -> Record {
        Record {
            proc_start: start.into(),
            pid_domain: "linux::pid:[4026532696]".into(),
            program: None,
            ..rec(pid)
        }
    }

    const DOM: &str = "linux::pid:[4026532696]";

    #[test]
    fn a_linux_record_that_states_its_start_in_ticks_is_live_when_the_ticks_match() {
        // the lstart text of the table is irrelevant to a record that states ticks
        let t = WithTicks(
            FakeTable::default().with((10, 1), "Wed Dec 2 00:47:03 2026", "claude"),
            85117,
        );
        assert_eq!(check(&linux_rec(10, "85117"), &t, DOM), Liveness::Live);
    }

    #[test]
    fn a_linux_record_with_other_ticks_is_a_reused_pid() {
        let t = WithTicks(
            FakeTable::default().with((10, 1), "Wed Dec 2 00:47:03 2026", "claude"),
            99999,
        );
        assert_eq!(check(&linux_rec(10, "85117"), &t, DOM), Liveness::Reused);
    }

    #[test]
    fn a_record_in_ticks_cannot_be_checked_by_a_table_with_no_ticks_and_is_never_live() {
        let t = FakeTable::default().with((10, 1), "Wed Dec 2 00:47:03 2026", "claude");
        let got = check(&linux_rec(10, "85117"), &t, DOM);
        assert_eq!(got, Liveness::Unreadable);
        assert_ne!(got, Liveness::Live);
    }

    #[test]
    fn a_record_in_ticks_of_the_wrong_program_is_not_the_harness() {
        let t = WithTicks(FakeTable::default().with((10, 1), "x", "vim"), 85117);
        assert_eq!(
            check(&linux_rec(10, "85117"), &t, DOM),
            Liveness::NotHarness
        );
    }

    #[test]
    fn a_record_that_states_lstart_text_still_compares_the_text_even_when_ticks_exist() {
        let t = WithTicks(FakeTable::default().with((10, 1), T, "claude"), 1);
        assert_eq!(check(&rec(10), &t, "darwin"), Liveness::Live);
        let t = WithTicks(
            FakeTable::default().with((10, 1), "Sat Nov 7 09:00:00 2026", "claude"),
            1,
        );
        assert_eq!(check(&rec(10), &t, "darwin"), Liveness::Reused);
    }

    #[test]
    fn the_other_domain_is_still_decided_before_anything_is_read() {
        let t = WithTicks(FakeTable::default(), 85117);
        assert_eq!(
            check(&linux_rec(10, "85117"), &t, "linux"),
            Liveness::OtherDomain
        );
    }

    #[test]
    fn program_name_must_be_exactly_claude() {
        assert!(is_claude_code("claude"));
        assert!(is_claude_code("/opt/x/claude"));
        assert!(!is_claude_code("claude-helper"));
        assert!(!is_claude_code("notclaude"));
        assert!(!is_claude_code(""));
    }

    #[test]
    fn a_native_copy_started_by_its_versioned_path_is_the_harness() {
        // The native installer links `~/.local/bin/claude` to `~/.local/share/claude/versions/<semver>`. Started by the
        // link, `comm` is `claude`; started by the resolved path, procps on Linux printed `2.1.337` (observed
        // 2026-12-05, Claude Code 2.1.337, research note section 62) and macOS prints that path.
        assert!(is_claude_code("2.1.337"));
        assert!(is_claude_code(
            "/home/u/.local/share/claude/versions/2.1.337"
        ));
        assert!(is_claude_code("2.1.337-beta.1"));
        assert!(!is_claude_code("2.1"));
        assert!(!is_claude_code("2.1.x"));
        assert!(!is_claude_code("/usr/bin/2.1.337"));
        assert!(!is_claude_code("/tmp/versions/2.1.337"));
        assert!(!is_claude_code("2.1.337 extra"));
    }

    #[test]
    fn a_retitled_background_session_is_still_the_harness() {
        // a background session (registry kind "bg") rewrites its process title: `ps -o comm=` prints
        // "claude bg-spare" (#1313)
        assert!(is_claude_code("claude bg-spare"));
        assert!(is_claude_code("claude bg-pty-host"));
        assert!(is_claude_code("/Users/x y/.local/bin/claude"));
        assert!(!is_claude_code("claude-helper bg-spare"));
        assert!(!is_claude_code("notclaude bg-spare"));
        assert!(!is_claude_code("zsh claude"));
        assert!(!is_claude_code("/tmp/claude x"));
    }
}

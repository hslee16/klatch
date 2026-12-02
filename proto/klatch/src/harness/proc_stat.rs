//! What Linux says about a process start time and a pid namespace, as a real Claude Code registry record uses them (#171).
//!
//! Observed 2026-12-02 with Claude Code 2.1.334 on Debian 12 (aarch64, a container): the record
//! `~/.claude/sessions/<pid>.json` has `"procStart":"85117"`, the process's start time in clock ticks since boot (field 22 of
//! `/proc/<pid>/stat`, `getconf CLK_TCK` 100), not the `ps -o lstart=` text macOS records, and
//! `"pidDomain":"linux::pid:[4026532696]"`, `linux::` followed by the process's pid namespace link
//! (`readlink /proc/<pid>/ns/pid` printed `pid:[4026532696]`). `ps -o comm=` printed `claude`.

/// The start time, in clock ticks since boot, from the text of `/proc/<pid>/stat`: the 22nd field. The program name (field 2) is
/// in parentheses and may hold spaces and parentheses, so the fields are counted after the last `)`.
pub fn parse_stat_start_ticks(stat: &str) -> Option<u64> {
    let after = &stat[stat.rfind(')')? + 1..];
    // after the name: state is field 3, so the 22nd field is the 20th word here
    after.split_whitespace().nth(19)?.parse().ok()
}

/// The start time of `pid` in clock ticks since boot, read from `/proc`; `None` when there is no `/proc` (not Linux), no such
/// process, or the file does not parse.
pub fn read_start_ticks(pid: u32) -> Option<u64> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    parse_stat_start_ticks(&std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?)
}

/// The pid domain a Linux process in the namespace named by `link` (the target of `/proc/<pid>/ns/pid`, for example
/// `pid:[4026532696]`) writes into the registry: `linux::` and the link. A link that is not of that form gives the bare `linux`,
/// which no real record carries, so such a machine reads every record as another domain (safe).
pub fn pid_domain_from_ns_link(link: &str) -> String {
    let link = link.trim_end_matches(['\n', '\r']);
    let digits = link.strip_prefix("pid:[").and_then(|r| r.strip_suffix(']'));
    if digits.is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit())) {
        format!("linux::{link}")
    } else {
        "linux".to_string()
    }
}

/// The pid domain of this process on Linux.
pub fn linux_pid_domain() -> String {
    match std::fs::read_link("/proc/self/ns/pid") {
        Ok(link) => pid_domain_from_ns_link(&link.to_string_lossy()),
        Err(_) => "linux".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::record::parse_record;

    /// A `/proc/<pid>/stat` line of a real Claude Code (pid 94), start time field 22.
    const STAT: &str = "94 (claude) S 31 94 31 34816 94 4194304 20933 0 0 0 63 12 0 0 20 0 11 0 85117 1251581952 33301 18446744073709551615 1 1 0 0 0 0 0 4096 17 0 0 0 0 0 0 0 0 0 0 0 0 0 0";
    /// The record that Claude Code 2.1.334 wrote for that session on Linux (fields as observed, a session id and a pid).
    const REAL_RECORD: &str = r#"{"pid":32,"sessionId":"847eaefa-bf3f-4f57-bfef-674c73104cfb","cwd":"/tmp/w","startedAt":1796172376635,"procStart":"80347","version":"2.1.334","peerProtocol":1,"peerFeatures":["notify_idle","reply_across_default_dirs","artifact_yield"],"kind":"interactive","entrypoint":"cli","pidDomain":"linux::pid:[4026532696]","asksForConvertedSkills":null,"messagingSocketPath":"/tmp/cc-socks/32.sock","name":"w-34","nameSource":"derived","nameSince":1796172376635,"status":"idle","updatedAt":1796172376696,"statusUpdatedAt":1796172376696}"#;

    #[test]
    fn the_start_ticks_are_the_22nd_field() {
        assert_eq!(parse_stat_start_ticks(STAT), Some(85117));
    }

    #[test]
    fn a_program_name_with_spaces_and_parentheses_does_not_shift_the_fields() {
        let s = STAT.replace("(claude)", "(a b) c)");
        assert_eq!(parse_stat_start_ticks(&s), Some(85117));
        let s = STAT.replace("(claude)", "(x) (y)");
        assert_eq!(parse_stat_start_ticks(&s), Some(85117));
    }

    #[test]
    fn text_that_is_not_a_stat_line_gives_none() {
        for bad in [
            "",
            "94",
            "94 (claude)",
            "94 (claude) S 31",
            "no parens at all 1 2 3",
            "94 (claude) S x",
        ] {
            assert_eq!(parse_stat_start_ticks(bad), None, "{bad:?}");
        }
        // the 22nd field not a number
        let s = STAT.replace("85117", "soon");
        assert_eq!(parse_stat_start_ticks(&s), None);
    }

    #[test]
    fn the_pid_domain_is_linux_and_the_namespace_link() {
        assert_eq!(
            pid_domain_from_ns_link("pid:[4026532696]"),
            "linux::pid:[4026532696]"
        );
        assert_eq!(
            pid_domain_from_ns_link("pid:[4026531836]\n"),
            "linux::pid:[4026531836]"
        );
    }

    #[test]
    fn a_link_of_another_shape_gives_the_bare_name_that_no_record_carries() {
        for bad in [
            "",
            "net:[1]",
            "pid:[]",
            "pid:[x]",
            "pid:[1] extra",
            "../pid:[1]",
        ] {
            assert_eq!(pid_domain_from_ns_link(bad), "linux", "{bad:?}");
        }
    }

    #[test]
    fn the_record_real_claude_code_wrote_on_linux_parses_with_its_start_ticks_and_domain() {
        let r = parse_record(REAL_RECORD).expect("a real record parses");
        assert_eq!(r.pid, 32);
        assert_eq!(r.proc_start, "80347");
        assert_eq!(r.pid_domain, "linux::pid:[4026532696]");
        assert_eq!(r.name.as_deref(), Some("w-34"));
    }

    #[test]
    fn on_linux_this_process_has_start_ticks_and_a_namespace_domain() {
        if cfg!(target_os = "linux") {
            assert!(read_start_ticks(std::process::id()).is_some());
            assert!(
                linux_pid_domain().starts_with("linux::pid:["),
                "{}",
                linux_pid_domain()
            );
            assert_eq!(read_start_ticks(u32::MAX), None);
        } else {
            assert_eq!(read_start_ticks(std::process::id()), None, "no /proc here");
        }
    }
}

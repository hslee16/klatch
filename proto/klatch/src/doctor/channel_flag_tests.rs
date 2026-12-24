//! The doctor line for a session launched with the channel flag that runs no klatch channel server (#3213).

use super::*;
use klatch::harness::Record;

fn record(pid: u32, name: Option<&str>) -> Record {
    Record {
        pid,
        session_id: format!("sess-{pid}"),
        cwd: "/work/backend".into(),
        name: name.map(String::from),
        proc_start: "2026-12-23 10:00:00".into(),
        pid_domain: "d".into(),
        program: None,
    }
}

const FLAGGED: &str = "claude --dangerously-load-development-channels server:klatch";

fn lines(table: &str, live: &[Record]) -> Vec<(Status, String, Option<String>)> {
    let mut r = Report { lines: Vec::new() };
    session::report_channel_flags(&mut r, live, table);
    r.lines
}

#[test]
fn a_flagged_session_without_a_channel_server_is_a_warning_that_names_it_and_the_fix() {
    let got = lines(&format!("10 1 {FLAGGED}\n"), &[record(10, Some("backend"))]);
    assert_eq!(got.len(), 1, "{got:?}");
    let (status, line, fix) = &got[0];
    assert_eq!(*status, Status::Warn);
    assert!(line.contains("backend"), "{line}");
    assert!(line.contains("pid 10"), "{line}");
    assert!(line.contains("no klatch channel server"), "{line}");
    let fix = fix.as_deref().unwrap();
    assert!(fix.contains("klatch init --channel"), "{fix}");
    assert!(fix.contains("restart"), "{fix}");
    assert!(fix.contains("/mcp reconnect"), "{fix}");
}

#[test]
fn the_fix_warns_that_pinning_the_name_renames_a_member_that_had_a_discovered_name() {
    let got = lines(&format!("10 1 {FLAGGED}\n"), &[record(10, None)]);
    let fix = got[0].2.as_deref().unwrap();
    assert!(fix.contains("KLATCH_NAME"), "{fix}");
    assert!(fix.contains("@mentions"), "{fix}");
}

#[test]
fn a_session_with_its_channel_server_adds_nothing() {
    let table = format!("10 1 {FLAGGED}\n11 10 /opt/homebrew/bin/klatch-server channel\n");
    assert!(lines(&table, &[record(10, Some("landing"))]).is_empty());
}

#[test]
fn no_flagged_session_adds_nothing() {
    assert!(lines("10 1 claude --resume x\n", &[record(10, None)]).is_empty());
}

#[test]
fn the_line_never_carries_the_command_line() {
    let table =
        "10 1 claude --dangerously-load-development-channels server:klatch --secret hunter2\n";
    let got = lines(table, &[record(10, Some("backend"))]);
    assert!(!format!("{got:?}").contains("hunter2"), "{got:?}");
}

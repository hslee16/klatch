//! The Codex records (#3198) through `observe_in_with`: the record `harness/codex` already holds for a Codex session is read
//! by the lease source too, so a claim of a session whose Codex process has ended lapses soon after, not at the end of its
//! full lease. A Codex record carries no program name; the program is `codex`, the one the writer looked for.

use super::piomp_tests::{Fake, NOW, START, Table};
use super::*;
use crate::harness::OwnRegistry;
use std::os::unix::fs::PermissionsExt;

struct Dirs {
    _d: crate::store::test_dir::TestDir,
    claude: FsRegistry,
    piomp: OwnRegistry,
    codex: OwnRegistry,
}

fn own(path: std::path::PathBuf) -> OwnRegistry {
    std::fs::create_dir_all(&path).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
    OwnRegistry {
        dir: path,
        uid: crate::harness::this_uid(),
    }
}

fn dirs(tag: &str) -> Dirs {
    let d = crate::store::test_dir::TestDir::new(&format!("codex-lease-{tag}"));
    let claude = d.join("sessions");
    std::fs::create_dir_all(&claude).unwrap();
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o700)).unwrap();
    Dirs {
        claude: FsRegistry { dir: claude },
        piomp: own(d.join("piomp")),
        codex: own(d.join("codex")),
        _d: d,
    }
}

/// A record as `write_session_record` of `harness/codex` writes it today: no program.
fn put_codex(d: &Dirs, pid: u32, session: &str) {
    let json = format!(
        r#"{{"pid":{pid},"sessionId":"{session}","cwd":"/w","procStart":"{START}","pidDomain":"darwin"}}"#
    );
    let path = d.codex.dir.join(format!("{pid}.json"));
    std::fs::write(&path, json).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
}

fn seen(d: &Dirs, table: &Table, session: &str, with_codex: bool) -> Option<Observed> {
    let procs: Vec<u32> = table.0.keys().copied().collect();
    let host = Fake(procs.clone());
    let alive = Some(procs.into_iter().collect());
    let _ = NOW;
    observe_in_with(
        (
            &d.claude,
            Some(&d.piomp),
            if with_codex { Some(&d.codex) } else { None },
        ),
        table,
        &host,
        "darwin",
        session,
        &alive,
    )
}

#[test]
fn a_live_codex_process_is_not_gone() {
    let d = dirs("live");
    put_codex(&d, 8000, "cx-session");
    let table = Table::default().with(8000, START, "codex");
    let o = seen(&d, &table, "cx-session", true).expect("the record is read");
    assert_ne!(o.verdict, Verdict::Gone);
}

#[test]
fn an_ended_codex_process_reads_as_gone() {
    let d = dirs("gone");
    put_codex(&d, 8000, "cx-session");
    assert_eq!(
        seen(&d, &Table::default(), "cx-session", true)
            .unwrap()
            .verdict,
        Verdict::Gone
    );
}

#[test]
fn a_pid_reused_by_another_program_reads_as_gone() {
    let d = dirs("reused");
    put_codex(&d, 8000, "cx-session");
    let table = Table::default().with(8000, START, "node");
    assert_eq!(
        seen(&d, &table, "cx-session", true).unwrap().verdict,
        Verdict::Gone
    );
}

#[test]
fn a_pid_restarted_later_reads_as_gone() {
    let d = dirs("restarted");
    put_codex(&d, 8000, "cx-session");
    let table = Table::default().with(8000, "Sat Nov 28 09:00:00 2026", "codex");
    assert_eq!(
        seen(&d, &table, "cx-session", true).unwrap().verdict,
        Verdict::Gone
    );
}

#[test]
fn a_record_of_another_session_says_nothing() {
    let d = dirs("other");
    put_codex(&d, 8000, "cx-session");
    assert!(seen(&d, &Table::default(), "someone-else", true).is_none());
}

#[test]
fn without_the_codex_directory_nothing_is_read() {
    let d = dirs("off");
    put_codex(&d, 8000, "cx-session");
    assert!(seen(&d, &Table::default(), "cx-session", false).is_none());
}

#[test]
fn two_records_of_one_session_that_do_not_all_read_as_gone_leave_the_lease_alone() {
    let d = dirs("two");
    put_codex(&d, 8000, "cx-session");
    put_codex(&d, 8001, "cx-session");
    let table = Table::default().with(8000, START, "codex");
    assert!(seen(&d, &table, "cx-session", true).is_none());
}

#[test]
fn two_records_of_one_session_that_both_read_as_gone_are_gone() {
    let d = dirs("both-gone");
    put_codex(&d, 8000, "cx-session");
    put_codex(&d, 8001, "cx-session");
    assert_eq!(
        seen(&d, &Table::default(), "cx-session", true)
            .unwrap()
            .verdict,
        Verdict::Gone
    );
}

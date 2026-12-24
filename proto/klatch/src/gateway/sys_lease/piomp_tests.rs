//! The Pi and omp records (#3185) through `observe_in_with`: klatch's own record of a harness the Claude Code registry does
//! not know, checked the same way (the pid, its start, the program it was recorded under).

use super::*;
use crate::harness::{Lookup, OwnRegistry, ProcInfo, Status};
use std::collections::HashMap;
use std::os::unix::fs::PermissionsExt;

pub(super) const NOW: u64 = 10_000_000;
pub(super) const START: &str = "Fri Nov 27 01:00:00 2026";

#[derive(Default)]
pub(super) struct Table(pub(super) HashMap<u32, ProcInfo>);

impl Table {
    pub(super) fn with(mut self, pid: u32, start: &str, command: &str) -> Table {
        self.0.insert(
            pid,
            ProcInfo {
                ppid: 1,
                start_utc: start.into(),
                command: command.into(),
            },
        );
        self
    }
}

impl ProcessTable for Table {
    fn lookup(&self, pid: u32) -> Lookup {
        self.0
            .get(&pid)
            .cloned()
            .map_or(Lookup::Missing, Lookup::Found)
    }
}

pub(super) struct Fake(pub(super) Vec<u32>);

impl Host for Fake {
    fn now_ms(&self) -> u64 {
        NOW
    }
    fn procs(&self) -> Option<Vec<ProcRow>> {
        Some(
            self.0
                .iter()
                .map(|pid| ProcRow {
                    pid: *pid,
                    ppid: 1,
                    state: 'S',
                    cpu_ms: 10,
                    elapsed_ms: None,
                })
                .collect(),
        )
    }
    fn turn(&self, _: u32) -> Turn {
        Turn {
            status: Some(Status::Idle),
            updated_ms: Some(NOW - 60_000),
        }
    }
    fn transcript(&self, _: &Record) -> Option<FileMeta> {
        None
    }
    fn task_output(&self, _: &Record) -> Option<FileMeta> {
        None
    }
}

struct Dirs {
    _d: crate::store::test_dir::TestDir,
    claude: FsRegistry,
    own: OwnRegistry,
}

fn dirs(tag: &str) -> Dirs {
    let d = crate::store::test_dir::TestDir::new(&format!("piomp-lease-{tag}"));
    let claude = d.join("sessions");
    let own = d.join("piomp");
    for p in [&claude, &own] {
        std::fs::create_dir_all(p).unwrap();
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    Dirs {
        claude: FsRegistry { dir: claude },
        own: OwnRegistry {
            dir: own,
            uid: crate::harness::this_uid(),
        },
        _d: d,
    }
}

fn put_own(d: &Dirs, pid: u32, session: &str, program: &str) {
    let json = format!(
        r#"{{"pid":{pid},"sessionId":"{session}","cwd":"/w","procStart":"{START}","pidDomain":"darwin","program":"{program}"}}"#
    );
    let path = d.own.dir.join(format!("{pid}.json"));
    std::fs::write(&path, json).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
}

fn seen(d: &Dirs, table: &Table, session: &str) -> Option<Observed> {
    let procs: Vec<u32> = table.0.keys().copied().collect();
    let host = Fake(procs.clone());
    let alive = Some(procs.into_iter().collect());
    observe_in_with(
        (&d.claude, Some(&d.own), None),
        table,
        &host,
        "darwin",
        session,
        &alive,
    )
}

#[test]
fn a_live_pi_process_is_not_gone() {
    let d = dirs("live");
    put_own(&d, 7000, "pi-session", "node");
    let table = Table::default().with(7000, START, "node");
    let o = seen(&d, &table, "pi-session").expect("the record is read");
    assert_ne!(o.verdict, Verdict::Gone);
}

#[test]
fn an_ended_pi_process_reads_as_gone() {
    let d = dirs("gone");
    put_own(&d, 7000, "pi-session", "node");
    assert_eq!(
        seen(&d, &Table::default(), "pi-session").unwrap().verdict,
        Verdict::Gone
    );
}

#[test]
fn a_pid_reused_by_another_program_reads_as_gone() {
    let d = dirs("reused");
    put_own(&d, 7000, "pi-session", "bun");
    let table = Table::default().with(7000, START, "python3");
    assert_eq!(
        seen(&d, &table, "pi-session").unwrap().verdict,
        Verdict::Gone
    );
}

#[test]
fn a_session_with_no_record_is_not_probed() {
    let d = dirs("none");
    put_own(&d, 7000, "pi-session", "node");
    let table = Table::default().with(7000, START, "node");
    assert_eq!(seen(&d, &table, "another-session"), None);
}

#[test]
fn a_claude_record_and_a_pi_record_of_one_session_disagree_so_nothing_is_decided() {
    // two records name one session: nothing here can tell the real one from a forged one, so the lease is left alone
    let d = dirs("both");
    put_own(&d, 7000, "shared", "node");
    let json = format!(
        r#"{{"pid":5000,"sessionId":"shared","cwd":"/w","procStart":"{START}","pidDomain":"darwin","status":"idle","statusUpdatedAt":1}}"#
    );
    std::fs::write(d.claude.dir.join("5000.json"), json).unwrap();
    let table = Table::default()
        .with(7000, START, "node")
        .with(5000, START, "claude");
    assert_eq!(seen(&d, &table, "shared"), None);
}

//! One pass over several holders reads the process table once (#2499), and answers each holder as a single
//! `observe_in` would.

use super::*;
use crate::harness::{Lookup, ProcInfo, Status};
use std::cell::Cell;
use std::rc::Rc;

const NOW: u64 = 10_000_000;
const START: &str = "Fri Nov 27 01:00:00 2026";

/// A table that counts how often it is pinned (a pin stands for one `ps -A`).
struct Counting {
    pins: Rc<Cell<u32>>,
}

impl ProcessTable for Counting {
    fn lookup(&self, pid: u32) -> Lookup {
        if pid == 5000 || pid == 5001 {
            Lookup::Found(ProcInfo {
                ppid: 1,
                start_utc: START.into(),
                command: "claude".into(),
            })
        } else {
            Lookup::Missing
        }
    }
    fn pin(&self) -> Option<Box<dyn ProcessTable>> {
        self.pins.set(self.pins.get() + 1);
        // like the real snapshot, a pinned table does not pin again
        Some(Box::new(Counting {
            pins: Rc::new(Cell::new(0)),
        }))
    }
}

/// A host that counts its process listings.
struct Host2 {
    reads: Rc<Cell<u32>>,
}

impl Host for Host2 {
    fn now_ms(&self) -> u64 {
        NOW
    }
    fn procs(&self) -> Option<Vec<ProcRow>> {
        self.reads.set(self.reads.get() + 1);
        Some(
            [5000u32, 5001]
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

fn write(dir: &Path, pid: u32, session: &str) {
    let json = format!(
        r#"{{"pid":{pid},"sessionId":"{session}","cwd":"/w","procStart":"{START}","pidDomain":"darwin","status":"idle","statusUpdatedAt":1}}"#
    );
    std::fs::write(dir.join(format!("{pid}.json")), json).unwrap();
}

#[test]
fn three_holders_read_the_process_table_once() {
    let d = crate::store::test_dir::TestDir::new("batch-once");
    let sessions = d.join("sessions");
    std::fs::create_dir_all(&sessions).unwrap();
    write(&sessions, 5000, "s-live");
    write(&sessions, 5001, "s-live-2");
    let reg = FsRegistry { dir: sessions };
    let pins = Rc::new(Cell::new(0));
    let reads = Rc::new(Cell::new(0));
    let table = Counting { pins: pins.clone() };
    let host = Host2 {
        reads: reads.clone(),
    };
    let out = observe_many_in(
        (&reg, None, None),
        &table,
        &host,
        "darwin",
        &["s-live", "s-live-2", "s-absent"],
    );
    assert_eq!(out.len(), 3);
    assert!(out[0].is_some() && out[1].is_some());
    assert!(out[2].is_none(), "a session with no record is not probed");
    assert_eq!(pins.get(), 1, "one pin for the whole pass");
    assert_eq!(reads.get(), 1, "one listing for the whole pass");
}

#[test]
fn a_batch_answers_as_each_single_observation_would() {
    let d = crate::store::test_dir::TestDir::new("batch-same");
    let sessions = d.join("sessions");
    std::fs::create_dir_all(&sessions).unwrap();
    write(&sessions, 5000, "s-live");
    write(&sessions, 6000, "s-dead");
    let reg = FsRegistry { dir: sessions };
    let table = Counting {
        pins: Rc::new(Cell::new(0)),
    };
    let host = Host2 {
        reads: Rc::new(Cell::new(0)),
    };
    let all = observe_many_in(
        (&reg, None, None),
        &table,
        &host,
        "darwin",
        &["s-live", "s-dead"],
    );
    let alive = Some([5000u32, 5001].into_iter().collect());
    for (i, s) in ["s-live", "s-dead"].iter().enumerate() {
        assert_eq!(all[i], observe_in(&reg, &table, &host, "darwin", s, &alive));
    }
    assert_eq!(all[1].unwrap().verdict, Verdict::Gone);
}

/// A host with a file for every question, to see that the pass's host passes them on.
struct Files;

impl Host for Files {
    fn now_ms(&self) -> u64 {
        NOW
    }
    fn procs(&self) -> Option<Vec<ProcRow>> {
        None
    }
    fn turn(&self, _: u32) -> Turn {
        Turn {
            status: None,
            updated_ms: None,
        }
    }
    fn transcript(&self, _: &Record) -> Option<FileMeta> {
        Some(FileMeta {
            len: 1,
            modified_ms: 2,
        })
    }
    fn task_output(&self, _: &Record) -> Option<FileMeta> {
        Some(FileMeta {
            len: 3,
            modified_ms: 4,
        })
    }
}

#[test]
fn a_listed_host_hands_out_its_rows_and_asks_the_host_for_files() {
    let rec = crate::harness::parse_record(&format!(
        r#"{{"pid":5000,"sessionId":"s","procStart":"{START}","pidDomain":"darwin"}}"#
    ))
    .unwrap();
    let row = ProcRow {
        pid: 5000,
        ppid: 1,
        state: 'S',
        cpu_ms: 10,
        elapsed_ms: None,
    };
    let listed = Listed {
        inner: &Files,
        rows: Some(vec![row]),
    };
    assert_eq!(listed.procs(), Some(vec![row]));
    assert_eq!(listed.transcript(&rec).map(|f| f.len), Some(1));
    assert_eq!(listed.task_output(&rec).map(|f| f.len), Some(3));
}

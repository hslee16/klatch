use super::*;
use crate::harness::liveness::fake::{FakeTable, UnreadableTable};
use crate::harness::record::parse_record;

const T: &str = "Fri Nov 6 03:04:05 2026";
const D: &str = "darwin";

// klatch (30) -> shell (20) -> node (10, the harness) -> terminal (5) -> launchd (1); vim (4) is not an ancestor
fn tree() -> FakeTable {
    FakeTable::default()
        .with((30, 20), "Sat Nov 7 10:00:00 2026", "klatch")
        .with((20, 10), "Sat Nov 7 09:59:59 2026", "zsh")
        .with((10, 5), T, "node")
        .with((5, 1), "Fri Nov 6 01:00:00 2026", "Terminal")
        .with((4, 1), "Fri Nov 6 02:00:00 2026", "vim")
        .with((1, 0), "Thu Nov 5 00:00:00 2026", "launchd")
}

fn dir(tag: &str) -> crate::store::test_dir::TestDir {
    crate::store::test_dir::TestDir::new(&format!("piomprec-{tag}"))
}

fn facts() -> SessionFacts<'static> {
    SessionFacts {
        session_id: "0b1f3c2e-aaaa-4bbb-8ccc-123456789abc",
        cwd: "/w/x",
        name: Some("pi-x"),
    }
}

fn write_in(d: &Path, from: u32, declared: u32, t: &dyn ProcessTable) -> Result<u32, NotRecorded> {
    write_session_record(d, (from, declared), &facts(), (t, D))
}

#[test]
fn a_declared_ancestor_is_recorded_with_its_start_and_program() {
    let d = dir("ok");
    let rec_dir = d.join("piomp");
    assert_eq!(write_in(&rec_dir, 30, 10, &tree()), Ok(10));
    let text = std::fs::read_to_string(rec_dir.join("10.json")).unwrap();
    let rec = parse_record(&text).unwrap();
    assert_eq!(rec.pid, 10);
    assert_eq!(rec.session_id, "0b1f3c2e-aaaa-4bbb-8ccc-123456789abc");
    assert_eq!(rec.proc_start, T);
    assert_eq!(rec.pid_domain, D);
    assert_eq!(rec.name.as_deref(), Some("pi-x"));
    assert_eq!(rec.program.as_deref(), Some("node"));
}

#[test]
fn a_pid_that_is_not_an_ancestor_is_never_recorded() {
    let d = dir("notanc");
    let rec_dir = d.join("piomp");
    // a live process of the same user, but not above the caller: the forgery class of #1706
    assert_eq!(
        write_in(&rec_dir, 30, 4, &tree()),
        Err(NotRecorded::NotAncestor)
    );
    assert_eq!(
        write_in(&rec_dir, 30, 99, &tree()),
        Err(NotRecorded::NotAncestor)
    );
    assert!(
        !rec_dir.exists(),
        "nothing, not even the directory, is written"
    );
}

#[test]
fn the_callers_own_pid_is_not_a_harness() {
    let d = dir("self");
    let rec_dir = d.join("piomp");
    assert_eq!(
        write_in(&rec_dir, 30, 30, &tree()),
        Err(NotRecorded::NotAncestor)
    );
    assert!(!rec_dir.exists());
}

#[test]
fn an_unreadable_process_table_records_nothing() {
    let d = dir("unreadable");
    let rec_dir = d.join("piomp");
    assert_eq!(
        write_in(&rec_dir, 30, 10, &UnreadableTable),
        Err(NotRecorded::TableUnreadable)
    );
    assert!(!rec_dir.exists());
}

#[test]
fn a_second_write_of_the_same_session_replaces_the_record() {
    let d = dir("again");
    let rec_dir = d.join("piomp");
    assert_eq!(write_in(&rec_dir, 30, 10, &tree()), Ok(10));
    assert_eq!(write_in(&rec_dir, 30, 10, &tree()), Ok(10));
    let n = std::fs::read_dir(&rec_dir).unwrap().count();
    assert_eq!(n, 1, "one record, no leftovers");
}

#[test]
fn the_record_of_a_process_that_is_gone_is_pruned_by_the_next_write() {
    let d = dir("prune");
    let rec_dir = d.join("piomp");
    assert_eq!(write_in(&rec_dir, 30, 10, &tree()), Ok(10));
    // the harness ended; a new session writes a record from another tree
    let other = FakeTable::default()
        .with((60, 50), "Sun Nov 8 10:00:00 2026", "klatch")
        .with((50, 1), "Sun Nov 8 09:00:00 2026", "bun")
        .with((1, 0), "Thu Nov 5 00:00:00 2026", "launchd");
    assert_eq!(write_in(&rec_dir, 60, 50, &other), Ok(50));
    assert!(!rec_dir.join("10.json").exists(), "the dead one is pruned");
    assert!(rec_dir.join("50.json").exists());
}

#[test]
fn liveness_needs_the_recorded_program_not_a_fixed_name() {
    let rec = parse_record(&format!(
        r#"{{"pid":10,"sessionId":"s","cwd":"/w","procStart":"{T}","pidDomain":"{D}","program":"bun"}}"#
    ))
    .unwrap();
    let live = FakeTable::default().with((10, 1), T, "bun");
    assert_eq!(check_recorded(&rec, &live, D), Liveness::Live);
    // the pid was reused by another program that happens to start at the same second
    let swapped = FakeTable::default().with((10, 1), T, "node");
    assert_eq!(check_recorded(&rec, &swapped, D), Liveness::NotHarness);
    let later = FakeTable::default().with((10, 1), "Sat Nov 7 10:00:00 2026", "bun");
    assert_eq!(check_recorded(&rec, &later, D), Liveness::Reused);
    assert_eq!(
        check_recorded(&rec, &FakeTable::default(), D),
        Liveness::Dead
    );
    assert_eq!(check_recorded(&rec, &live, "linux"), Liveness::OtherDomain);
}

#[test]
fn a_record_without_a_program_is_never_live() {
    let rec = parse_record(&format!(
        r#"{{"pid":10,"sessionId":"s","cwd":"/w","procStart":"{T}","pidDomain":"{D}"}}"#
    ))
    .unwrap();
    let t = FakeTable::default().with((10, 1), T, "node");
    assert_eq!(check_recorded(&rec, &t, D), Liveness::NotHarness);
}

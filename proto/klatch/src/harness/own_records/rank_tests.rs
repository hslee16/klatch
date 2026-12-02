//! The order of a listing and the scan bound, pinned (#1706).

use super::*;
use std::time::{Duration, SystemTime};

fn touch(dir: &Path, pid: u32, when: SystemTime) {
    let f = dir.join(format!("{pid}.json"));
    std::fs::write(&f, "{}").unwrap();
    std::fs::File::options()
        .write(true)
        .open(&f)
        .unwrap()
        .set_modified(when)
        .unwrap();
}

#[test]
fn a_time_ahead_of_now_counts_as_now_so_only_the_name_orders_the_files_ahead() {
    // without the clamp to now a file 23 h ahead would outrank one 1 h ahead whatever its name
    let d = crate::store::test_dir::TestDir::new("rank-clamp");
    let now = SystemTime::now();
    touch(&d, 100, now + Duration::from_secs(3600));
    touch(&d, 200, now + Duration::from_secs(23 * 3600));
    touch(&d, 300, now - Duration::from_secs(60));
    let names = ordered_record_names(&d, 100, 0, None).unwrap().0;
    assert_eq!(names, ["100.json", "200.json", "300.json"]);
}

#[test]
fn running_pids_come_before_newer_files_of_pids_that_do_not_run() {
    let d = crate::store::test_dir::TestDir::new("rank-running");
    let now = SystemTime::now();
    touch(&d, 100, now);
    touch(&d, 200, now - Duration::from_secs(30 * 86_400));
    let alive: HashSet<u32> = [200].into_iter().collect();
    let names = ordered_record_names(&d, 100, 0, Some(&alive)).unwrap().0;
    assert_eq!(names, ["200.json", "100.json"]);
}

#[test]
fn the_scan_bound_is_65536_names_and_covers_what_is_opened() {
    assert_eq!(MAX_SCANNED, 65_536);
    const _: () = assert!(MAX_SCANNED >= MAX_OPENED && MAX_OPENED >= MAX_ENTRIES);
}

/// #1656: nothing pinned the production bound (a mutant that removed it survived), because every other test passes its own small
/// `scanned`. This builds the one directory that is large enough: exactly the bound, then a few over.
#[test]
fn the_production_scan_looks_at_no_more_than_max_scanned_entries_and_says_when_it_stopped_short() {
    let d = crate::store::test_dir::TestDir::new("scan-cap");
    let make = |from: usize, to: usize| {
        for n in from..=to {
            std::fs::File::create(d.join(format!("{n}.json"))).unwrap();
        }
    };
    let nobody_runs: HashSet<u32> = HashSet::new();
    // exactly the bound: every name is looked at and nothing was left out, so the pass is not cut
    make(1, MAX_SCANNED);
    assert_eq!(wanted_names(&d, |_| true).unwrap().len(), MAX_SCANNED);
    let whole = scan_records(&d, Some(&nobody_runs), |_| None).unwrap();
    assert!(
        !whole.truncated,
        "a directory of exactly the bound is read whole"
    );
    // a few over: the listing stops at the bound, and with no pid running only the entry bound can say the pass was cut
    make(MAX_SCANNED + 1, MAX_SCANNED + 5);
    assert_eq!(
        wanted_names(&d, |_| true).unwrap().len(),
        MAX_SCANNED,
        "the production listing looks at no more than the bound"
    );
    let cut = scan_records(&d, Some(&nobody_runs), |_| None).unwrap();
    assert!(
        cut.truncated,
        "five entries beyond the bound are unlooked at, and the pass says so"
    );
}

fn valid(dir: &Path, pid: u32) {
    let json = format!(
        r#"{{"pid":{pid},"sessionId":"s{pid}","cwd":"/w","procStart":"x","pidDomain":"darwin"}}"#
    );
    std::fs::write(dir.join(format!("{pid}.json")), json).unwrap();
}

fn scan(dir: &Path, scanned: usize, records: usize, opened: usize) -> Scan {
    scan_records_bounded(dir, scanned, records, opened, None, |n| {
        read_regular_named(dir, n)
    })
    .unwrap()
}

#[test]
fn a_listing_cut_at_the_record_bound_says_so_and_one_that_fits_does_not() {
    // #1706: a caller acting on a cut listing acts on a view that may lack the record that matters
    let d = crate::store::test_dir::TestDir::new("trunc-records");
    for pid in 1..=4 {
        valid(&d, pid);
    }
    let fits = scan(&d, 100, 4, 100);
    assert_eq!(fits.records.len(), 4);
    assert!(!fits.truncated, "exactly the bound is not a cut");
    let cut = scan(&d, 100, 3, 100);
    assert_eq!(cut.records.len(), 3);
    assert!(cut.truncated);
}

#[test]
fn a_listing_cut_by_the_open_or_scan_bound_says_so() {
    let d = crate::store::test_dir::TestDir::new("trunc-open");
    for pid in 1..=4 {
        valid(&d, pid);
    }
    assert!(scan(&d, 100, 100, 3).truncated, "open bound");
    assert!(scan(&d, 3, 100, 100).truncated, "scan bound");
    assert!(!scan(&d, 4, 100, 4).truncated);
}

#[test]
fn a_cut_that_leaves_only_pids_that_do_not_run_is_not_a_truncation_that_matters() {
    // the running pids are read first, so what a bound leaves unread can only read as gone
    let d = crate::store::test_dir::TestDir::new("trunc-running");
    for pid in 1..=4 {
        valid(&d, pid);
    }
    let read = |n: &str| read_regular_named(&d, n);
    let only_dead: HashSet<u32> = [1, 2].into_iter().collect();
    let s = scan_records_bounded(&d, 100, 3, 100, Some(&only_dead), read).unwrap();
    assert_eq!(s.records.len(), 3);
    assert!(!s.truncated, "one dead pid unread");
    let all: HashSet<u32> = (1..=4).collect();
    let s = scan_records_bounded(&d, 100, 3, 100, Some(&all), read).unwrap();
    assert!(s.truncated, "a running pid unread");
}

/// #1718 item 5 (mutant M8): the records of pids that do not run are read for their session ids up to the open bound, and
/// `dead_unread` is true exactly when the bound left some unread.
#[test]
fn the_dead_pid_pass_reads_to_the_open_bound_and_says_when_it_left_some() {
    let d = crate::store::test_dir::TestDir::new("dead-pass-bound");
    for pid in 1..=6 {
        valid(&d, pid);
    }
    let none_run: HashSet<u32> = HashSet::new();
    let read = |n: &str| read_regular_named(&d, n);
    // two records in full, the other four for their session ids: exactly the open bound, nothing left
    let all = scan_records_bounded(&d, 100, 2, 6, Some(&none_run), read).unwrap();
    assert_eq!((all.records.len(), all.dead_sessions.len()), (2, 4));
    assert!(
        !all.dead_unread,
        "the open bound met exactly leaves nothing unread"
    );
    assert!(!all.truncated);
    // one short of that: three read for their session ids, one left
    let short = scan_records_bounded(&d, 100, 2, 5, Some(&none_run), read).unwrap();
    assert_eq!((short.records.len(), short.dead_sessions.len()), (2, 3));
    assert!(
        short.dead_unread,
        "a bound that stops before the last name says so"
    );
    // with no process table the pass does not run at all, and nothing is claimed unread
    let blind = scan_records_bounded(&d, 100, 2, 6, None, read).unwrap();
    assert!(blind.dead_sessions.is_empty() && !blind.dead_unread);
}

/// #1718 item 5 (mutant M7): a file of a pid that does not run counts for its session id only when it is filed under the
/// pid its own record names, as a record read in full does.
#[test]
fn a_dead_pid_file_that_names_another_pid_gives_no_session_id() {
    let d = crate::store::test_dir::TestDir::new("dead-pass-filed");
    for pid in 1..=3 {
        valid(&d, pid);
    }
    // filed under 5, but the record inside says pid 99; older than the rest, so the dead-pid pass (not the full read) meets it
    let forged = d.join("5.json");
    std::fs::write(
        &forged,
        r#"{"pid":99,"sessionId":"forged","cwd":"/w","procStart":"x","pidDomain":"darwin"}"#,
    )
    .unwrap();
    std::fs::File::options()
        .write(true)
        .open(&forged)
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(3600))
        .unwrap();
    let none_run: HashSet<u32> = HashSet::new();
    let read = |n: &str| read_regular_named(&d, n);
    let s = scan_records_bounded(&d, 100, 1, 100, Some(&none_run), read).unwrap();
    assert!(
        !s.dead_sessions.iter().any(|id| id == "forged"),
        "{:?}",
        s.dead_sessions
    );
    assert_eq!(
        (s.records.len(), s.dead_sessions.len()),
        (1, 2),
        "the valid ones only"
    );
}

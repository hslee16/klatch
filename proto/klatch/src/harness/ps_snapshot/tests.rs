use super::*;

#[path = "../../../tests/common/orphan_guard.rs"]
mod orphan_guard;
use crate::harness::ancestry::{Miss, find_session, unregistered_agent_below};
use crate::harness::liveness::{Liveness, fake::FakeTable};
use crate::harness::record::{Record, Registry};
use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

const T: &str = "Fri Nov 6 03:04:05 2026";
const LIMITS: Limits = Limits {
    timeout: Duration::from_secs(5),
    cap: 1 << 20,
};

/// tool (30) -> shell (20) -> claude (10) -> terminal (5) -> launchd (1), as `ps -A -o pid=,ppid=,lstart=,comm=`.
const TABLE: &str = "    1     0 Thu Nov  5 00:00:00 2026 launchd
    5     1 Fri Nov  6 01:00:00 2026 Terminal
   10     5 Fri Nov  6 03:04:05 2026 claude
   20    10 Sat Nov  7 09:59:59 2026 /bin/zsh
   30    20 Sat Nov  7 10:00:00 2026 /Applications/My Tool/klatch
";

fn fake_table() -> FakeTable {
    FakeTable::default()
        .with((1, 0), "Thu Nov 5 00:00:00 2026", "launchd")
        .with((5, 1), "Fri Nov 6 01:00:00 2026", "Terminal")
        .with((10, 5), T, "claude")
        .with((20, 10), "Sat Nov 7 09:59:59 2026", "/bin/zsh")
        .with(
            (30, 20),
            "Sat Nov 7 10:00:00 2026",
            "/Applications/My Tool/klatch",
        )
}

fn snapshot() -> Snapshot {
    Snapshot(Some(parse_table(TABLE).expect("the table parses")))
}

struct Reg(Vec<Record>);
impl Registry for Reg {
    fn record_for(&self, pid: u32) -> Option<Record> {
        self.0.iter().find(|r| r.pid == pid).cloned()
    }
}
fn rec(pid: u32, start: &str) -> Record {
    Record {
        pid,
        session_id: format!("s{pid}"),
        cwd: "/w".into(),
        name: None,
        proc_start: start.into(),
        pid_domain: "darwin".into(),
    }
}

fn dir(tag: &str) -> crate::store::test_dir::TestDir {
    crate::store::test_dir::TestDir::new(&format!("ps-{tag}"))
}

/// A `ps` made of a shell script, run as `/bin/sh SCRIPT` so a freshly written executable is never exec'd (a fork in
/// another test thread can hold it open and fail the exec with "text file busy").
fn fake_ps(d: &std::path::Path, body: &str) -> PsAt {
    let script = d.join("fake-ps.sh");
    std::fs::write(&script, body).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o644)).unwrap();
    PsAt {
        program: Some(PathBuf::from("/bin/sh")),
        pre_args: vec![script.to_str().unwrap().into()],
        limits: LIMITS,
    }
}

/// A `ps` that prints the table and exits at once, leaving a descendant that holds the output pipe open for as long as the
/// directory `d` exists and the test process lives, for a minute at most (it checks every 50 ms, so it ends by itself soon
/// after the test drops its directory: no sleeper is left behind, #1692, #2939).
fn holder_script(d: &std::path::Path) -> String {
    format!(
        "(n=0; while [ -d '{dir}' ] && kill -0 $PPID 2> /dev/null && [ $n -lt 1200 ]; do sleep 0.05; n=$((n+1)); done) &\ncat '{table}'\nexit 0\n",
        dir = d.display(),
        table = d.join("t").display()
    )
}

/// A `ps` that prints the table and waits for `exit` to be opened, leaving a descendant that holds the output pipe open
/// until `hold` is opened.
fn hand_over_script(
    hold: &std::path::Path,
    table: &std::path::Path,
    exit: &std::path::Path,
) -> String {
    // A FIFO nothing opens blocks for ever, so each of the two waiting shells has a guard: it kills the shell when the
    // test process ($PPID) is gone, or after 30 seconds (#2939).
    let guard = d_guard(hold);
    format!(
        "sh '{guard}' $PPID $$ 30 > /dev/null 2>&1 &\n(read _ < '{}') &\nsh '{guard}' $PPID $! 30 > /dev/null 2>&1 &\ncat '{}'\nread _ < '{}'\nexit 0\n",
        hold.display(),
        table.display(),
        exit.display()
    )
}

/// The guard script, written beside `fifo`.
fn d_guard(fifo: &std::path::Path) -> String {
    let path = fifo.with_file_name("orphan-guard.sh");
    fs_write(&path, orphan_guard::SCRIPT);
    path.display().to_string()
}

fn printing_table(d: &std::path::Path) -> PsAt {
    fs_write(&d.join("table.txt"), TABLE);
    let counter = d.join("calls");
    let body = format!(
        "echo run >> '{}'\ncat '{}'\n",
        counter.display(),
        d.join("table.txt").display()
    );
    fake_ps(d, &body)
}

fn fs_write(p: &std::path::Path, text: &str) {
    std::fs::write(p, text).unwrap();
}

/// Run `f` on a thread and give up after a few seconds, so a blocked call fails the test instead of hanging it (#1616).
fn within_seconds<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.recv_timeout(Duration::from_secs(20))
        .expect("the ps call blocked")
}

#[test]
fn the_snapshot_parses_the_fields_and_keeps_a_program_name_with_spaces() {
    let table = parse_table(TABLE).unwrap();
    assert_eq!(table.len(), 5);
    let info = &table[&10];
    assert_eq!((info.ppid, info.start_utc.as_str()), (5, T));
    assert_eq!(info.command, "claude");
    assert_eq!(table[&30].command, "/Applications/My Tool/klatch");
    assert_eq!(table[&20].start_utc, "Sat Nov 7 09:59:59 2026");
}

#[test]
fn a_row_that_does_not_parse_makes_the_whole_table_unreadable() {
    assert_eq!(parse_table("garbage\n"), None);
    assert_eq!(
        parse_table("  7   x Fri Nov  6 03:04:05 2026 claude\n"),
        None
    );
    assert_eq!(parse_table("  7   1 Fri Nov  6 claude\n"), None);
    assert_eq!(parse_table(""), None, "an empty table is not a table");
}

#[test]
fn a_pid_in_the_snapshot_is_found_and_one_not_in_it_is_missing() {
    let s = snapshot();
    assert!(matches!(s.lookup(10), Lookup::Found(i) if i.command == "claude"));
    assert_eq!(s.lookup(11), Lookup::Missing);
    assert_eq!(Snapshot(None).lookup(10), Lookup::Unreadable);
}

#[test]
fn the_snapshot_gives_the_walk_results_of_the_per_pid_table() {
    let reg = Reg(vec![rec(10, T)]);
    let (a, b) = (fake_table(), snapshot());
    for start in [30, 20, 10, 5, 1, 99] {
        assert_eq!(
            find_session(start, &a, &reg, "darwin"),
            find_session(start, &b, &reg, "darwin"),
            "find_session from {start}"
        );
    }
    let found = find_session(30, &b, &reg, "darwin").unwrap();
    assert_eq!(found.pid, 10);
    assert_eq!(
        unregistered_agent_below(30, &found, &a),
        unregistered_agent_below(30, &found, &b)
    );
    // a record whose start time differs, and one whose process is not the harness, are stale in both
    for stale in [
        rec(10, "Mon Nov 2 08:00:00 2026"),
        rec(5, "Fri Nov 6 01:00:00 2026"),
    ] {
        let reg = Reg(vec![stale]);
        let want = find_session(30, &a, &reg, "darwin");
        assert!(matches!(
            want,
            Err(Miss::Stale(Liveness::Reused | Liveness::NotHarness))
        ));
        assert_eq!(find_session(30, &b, &reg, "darwin"), want);
    }
}

#[test]
fn a_walk_over_the_real_program_spawns_it_once() {
    let d = dir("once");
    let ps = printing_table(&d);
    let reg = Reg(vec![rec(10, T)]);
    let found = find_session(30, &ps, &reg, "darwin").expect("the session is found");
    assert_eq!(found.pid, 10);
    let calls = std::fs::read_to_string(d.join("calls")).unwrap();
    assert_eq!(
        calls.lines().count(),
        1,
        "one ps for the whole walk: {calls}"
    );
    assert_eq!(unregistered_agent_below(30, &found, &ps), None);
    let calls = std::fs::read_to_string(d.join("calls")).unwrap();
    assert_eq!(calls.lines().count(), 2, "and one for the next walk");
}

#[test]
fn a_ps_that_prints_nothing_or_fails_is_an_unreadable_table() {
    let d = dir("fail");
    assert_eq!(fake_ps(&d, "exit 1\n").lookup(10), Lookup::Unreadable);
    assert_eq!(
        fake_ps(&d, "echo '  1 0 bad'\n").lookup(10),
        Lookup::Unreadable
    );
    assert_eq!(
        fake_ps(&d, "printf '\\377\\376'\n").lookup(10),
        Lookup::Unreadable
    );
    // a failing exit status is unreadable even when it printed good rows
    let body = format!("printf '%s' '{TABLE}'\nexit 1\n");
    assert_eq!(fake_ps(&d, &body).lookup(10), Lookup::Unreadable);
}

#[test]
fn a_program_that_cannot_start_is_an_unreadable_table() {
    let ps = PsAt {
        program: Some(PathBuf::from("/nonexistent/ps")),
        pre_args: vec![],
        limits: LIMITS,
    };
    assert_eq!(ps.lookup(10), Lookup::Unreadable);
}

#[test]
fn no_fixed_ps_is_no_process_table_and_never_a_search_of_path() {
    let none = PsAt {
        program: None,
        pre_args: vec![],
        limits: LIMITS,
    };
    assert_eq!(none.lookup(std::process::id()), Lookup::Unreadable);
    assert_eq!(fixed_ps_in(&["/nonexistent/ps", "/also/not/there"]), None);
    assert_eq!(fixed_ps_in(&["ps"]), None, "a bare name is never looked up");
    // a relative path to a real executable is not an absolute path either
    let relative = format!("{}bin/sh", "../".repeat(40));
    assert!(std::fs::metadata(&relative).is_ok(), "the fixture resolves");
    assert_eq!(fixed_ps_in(&[relative.as_str()]), None);
}

#[test]
fn the_fixed_ps_is_the_first_regular_executable_of_the_list() {
    let d = dir("fixed");
    let (plain, exe, dirx) = (d.join("plain"), d.join("exe"), d.join("dir"));
    fs_write(&plain, "x");
    std::fs::set_permissions(&plain, std::fs::Permissions::from_mode(0o644)).unwrap();
    fs_write(&exe, "x");
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::create_dir(&dirx).unwrap();
    let list = [
        dirx.to_str().unwrap(),
        plain.to_str().unwrap(),
        exe.to_str().unwrap(),
    ];
    assert_eq!(fixed_ps_in(&list), Some(exe.clone()));
    assert_eq!(
        fixed_ps_in(&list[..2]),
        None,
        "a directory or a non-executable is not ps"
    );
}

#[test]
fn this_system_has_a_fixed_ps() {
    let ps = fixed_ps_in(&PS_CANDIDATES).expect("a fixed ps exists on macOS and Linux");
    assert!(ps.is_absolute());
}

#[test]
fn the_child_gets_a_cleared_environment() {
    let d = dir("env");
    let ps = fake_ps(
        &d,
        &format!(
            "env > '{}'\ncat '{}'\n",
            d.join("env").display(),
            d.join("t").display()
        ),
    );
    fs_write(&d.join("t"), TABLE);
    assert!(matches!(ps.lookup(10), Lookup::Found(_)));
    let env = std::fs::read_to_string(d.join("env")).unwrap();
    for inherited in ["HOME=", "USER=", "PATH=", "KLATCH_"] {
        assert!(!env.contains(inherited), "{inherited} leaked: {env}");
    }
    assert!(env.contains("TZ=UTC"), "{env}");
    assert!(env.contains("LC_ALL=C"), "{env}");
}

#[test]
fn a_ps_that_hangs_is_killed_after_the_timeout_and_gives_unknown() {
    let d = dir("hang");
    let mut ps = fake_ps(
        &d,
        &format!("echo $$ > '{}'\nexec sleep 60\n", d.join("pid").display()),
    );
    ps.limits.timeout = Duration::from_millis(300);
    let started = Instant::now();
    let got = within_seconds(move || ps.lookup(10));
    assert_eq!(got, Lookup::Unreadable);
    assert!(started.elapsed() < Duration::from_secs(15));
    let pid: i32 = std::fs::read_to_string(d.join("pid"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    // the child is gone (killed and reaped), not left running
    assert_eq!(
        unsafe { libc::kill(pid, 0) },
        -1,
        "the hung ps was left alive"
    );
}

#[test]
fn output_past_the_cap_is_unreadable_even_when_it_parses_and_exits_cleanly() {
    let d = dir("cap");
    // 400 rows, each of a different pid (a repeated pid is not a table) and all of one length
    let row = "100 1 Fri Nov  6 03:04:05 2026 claude\n";
    let body = "i=0\nwhile [ $i -lt 400 ]; do echo \"$((i+100)) 1 Fri Nov  6 03:04:05 2026 claude\"; i=$((i+1)); done\nexit 0\n";
    let mut ps = fake_ps(&d, body);
    // a cap on a row boundary: the cut output still parses, so only the cap refuses it
    ps.limits.cap = row.len() * 3;
    assert_eq!(within_seconds(move || ps.lookup(100)), Lookup::Unreadable);
    // the same output under a roomy cap is a table: only the cap made it unreadable
    let mut roomy = fake_ps(&d, body);
    roomy.limits.cap = 1 << 24;
    assert!(matches!(
        within_seconds(move || roomy.lookup(100)),
        Lookup::Found(_)
    ));
}

#[test]
fn a_pid_no_system_can_number_is_missing_without_running_ps() {
    let d = dir("limit");
    let ps = printing_table(&d);
    assert_eq!(ps.lookup(u32::MAX - 1), Lookup::Missing);
    assert!(!d.join("calls").exists(), "ps was not asked");
}

fn calls(d: &std::path::Path) -> usize {
    std::fs::read_to_string(d.join("calls"))
        .unwrap()
        .lines()
        .count()
}

#[test]
fn listing_sessions_and_finding_a_parent_each_spawn_ps_once() {
    let d = dir("others");
    let ps = printing_table(&d);
    let reg = Reg(vec![rec(10, T), rec(5, "Fri Nov 6 01:00:00 2026")]);
    let listing = Records(vec![rec(10, T), rec(20, "Sat Nov 7 09:59:59 2026")]);
    let found = crate::harness::list(&listing, &ps, "darwin");
    assert_eq!((found.live.len(), found.ignored.len()), (1, 1));
    assert_eq!(calls(&d), 1, "one ps for the whole listing");
    let session = find_session(30, &ps, &reg, "darwin").unwrap();
    let before = calls(&d);
    let _ = crate::harness::find_parent(&session, &ps, &reg, "darwin");
    assert_eq!(calls(&d), before + 1, "one ps for the parent walk");
}

struct Records(Vec<Record>);
impl Registry for Records {
    fn record_for(&self, pid: u32) -> Option<Record> {
        self.0.iter().find(|r| r.pid == pid).cloned()
    }
    fn records(&self) -> (Vec<Record>, usize) {
        (self.0.clone(), 0)
    }
}

#[test]
fn recording_a_codex_session_spawns_ps_once_for_the_walk_and_the_prune() {
    let d = dir("codex");
    let table = TABLE.replace(
        "   10     5 Fri Nov  6 03:04:05 2026 claude",
        "   10     5 Fri Nov  6 03:04:05 2026 codex",
    );
    let ps = printing_table(&d);
    fs_write(&d.join("table.txt"), &table);
    let out = d.join("out");
    std::fs::create_dir(&out).unwrap();
    std::fs::set_permissions(&out, std::fs::Permissions::from_mode(0o700)).unwrap();
    // two stale records for the prune to judge: each used to cost three more ps runs
    for pid in [20, 30] {
        let text = format!(
            r#"{{"pid":{pid},"sessionId":"x","cwd":"/w","procStart":"Mon Nov 2 08:00:00 2026","pidDomain":"darwin"}}"#
        );
        fs_write(&out.join(format!("{pid}.json")), &text);
        std::fs::set_permissions(
            out.join(format!("{pid}.json")),
            std::fs::Permissions::from_mode(0o600),
        )
        .unwrap();
    }
    let facts = crate::harness::SessionFacts {
        session_id: "s",
        cwd: "/w",
        name: None,
    };
    assert_eq!(
        crate::harness::write_session_record(&out, 30, &facts, (&ps, "darwin")),
        Ok(10)
    );
    assert_eq!(calls(&d), 1);
    assert!(
        !out.join("20.json").exists() && !out.join("30.json").exists(),
        "the stale ones were pruned"
    );
}

#[test]
fn a_duplicate_pid_makes_the_whole_table_unreadable() {
    let dup = format!("{TABLE}   10     1 Sat Nov  7 11:11:11 2026 codex\n");
    assert_eq!(
        parse_table(&dup),
        None,
        "a later row must not override an earlier one"
    );
    // a second row for the same pid is a duplicate whether or not it names a program
    let blank = format!("{TABLE}   10     1 Sat Nov  7 11:11:11 2026\n");
    assert_eq!(
        parse_table(&blank),
        None,
        "a nameless duplicate is a duplicate"
    );
}

#[test]
fn a_program_that_leaves_a_child_holding_the_pipe_does_not_defeat_the_timeout() {
    let d = dir("forker");
    fs_write(&d.join("t"), TABLE);
    // prints a good table and exits at once, but leaves a sleeper that holds the output pipe open
    let mut ps = fake_ps(&d, &holder_script(&d));
    ps.limits.timeout = Duration::from_millis(300);
    let started = Instant::now();
    let got = within_seconds(move || ps.lookup(10));
    assert_eq!(
        got,
        Lookup::Unreadable,
        "output that never ended is not a table"
    );
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "the timeout took {:?}",
        started.elapsed()
    );
}

#[test]
fn runs_that_leave_a_child_holding_the_pipe_cannot_grow_the_reader_threads_without_bound() {
    static LIVE: AtomicUsize = AtomicUsize::new(0);
    let d = dir("leak");
    fs_write(&d.join("t"), TABLE);
    let ps = fake_ps(&d, &holder_script(&d));
    let limits = Limits {
        timeout: Duration::from_millis(20),
        cap: 1 << 20,
    };
    let args = ["-A"];
    for _ in 0..12 {
        let program = ps.program.as_deref().unwrap();
        let got = run_ps_gated(program, &ps.pre_args, &args, limits, &LIVE, 3);
        assert_eq!(got, None, "output that never ended is not a table");
        assert!(LIVE.load(Ordering::SeqCst) <= 3);
    }
    // The reader of each run that was let in is held while its holder keeps the pipe open, so after 12 runs exactly the
    // bound of them hold a slot and the other nine were refused at the bound. This reads the count, not how long a run took
    // (a refusal that took 15 ms or more on a busy machine was once read as "no run was refused", #1834).
    assert_eq!(
        LIVE.load(Ordering::SeqCst),
        3,
        "the first three runs hold their reader slots and no more were let in"
    );
}

/// #1692 item 6: the bound is on readers that outlive their run (a descendant holding the pipe), not on runs in flight,
/// so more parallel healthy runs than the bound are all answered.
#[test]
fn more_parallel_healthy_runs_than_the_reader_bound_are_all_answered() {
    static LIVE: AtomicUsize = AtomicUsize::new(0);
    let d = dir("parallel");
    fs_write(&d.join("t"), TABLE);
    let ps = fake_ps(
        &d,
        &format!("sleep 0.3\ncat '{}'\nexit 0\n", d.join("t").display()),
    );
    let program = ps.program.clone().unwrap();
    let pre = ps.pre_args.clone();
    let handles: Vec<_> = (0..12)
        .map(|_| {
            let (program, pre) = (program.clone(), pre.clone());
            std::thread::spawn(move || run_ps_gated(&program, &pre, &["-A"], LIMITS, &LIVE, 3))
        })
        .collect();
    let answered = handles
        .into_iter()
        .map(|h| h.join().unwrap())
        .filter(Option::is_some)
        .count();
    assert_eq!(
        answered, 12,
        "healthy runs in flight are not leaked readers"
    );
    assert_eq!(LIVE.load(Ordering::SeqCst), 0, "every slot is given back");
}

#[test]
fn output_handed_over_just_after_the_deadline_is_still_taken() {
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(20));
        let _ = sender.send(b"table".to_vec());
    });
    assert_eq!(
        recv_output(&receiver, Instant::now()),
        Some(b"table".to_vec())
    );
}

#[test]
fn the_test_program_needs_both_variables_and_an_absolute_path() {
    let os = |s: &str| Some(std::ffi::OsString::from(s));
    assert_eq!(
        test_program_from(os("/tmp/ps"), os("1")),
        Some(PathBuf::from("/tmp/ps"))
    );
    assert_eq!(
        test_program_from(os("/tmp/ps"), None),
        None,
        "no second variable"
    );
    assert_eq!(test_program_from(None, os("1")), None);
    assert_eq!(test_program_from(os("ps"), os("1")), None, "a bare name");
    assert_eq!(
        test_program_from(os("../ps"), os("1")),
        None,
        "a relative path"
    );
}

#[test]
fn this_process_does_not_read_the_test_program_without_the_second_variable() {
    // the real reader of the environment: the variable of the seam alone (it is not set by any test of this crate)
    assert!(std::env::var_os("KLATCH_TEST_PS").is_none());
    assert!(std::env::var_os(SEAMS_VAR).is_none());
    assert_eq!(test_program(), None);
}

#[test]
fn the_missing_process_table_is_one_fixed_line_and_a_present_one_says_nothing() {
    assert_eq!(
        no_process_table_notice(&["/nonexistent/ps"]),
        Some(NO_PROCESS_TABLE)
    );
    assert_eq!(
        no_process_table_notice(&["ps"]),
        Some(NO_PROCESS_TABLE),
        "a bare name is not a ps"
    );
    assert_eq!(no_process_table_notice(&PS_CANDIDATES), None);
    assert!(!NO_PROCESS_TABLE.contains('\n') && !NO_PROCESS_TABLE.contains('\u{2014}'));
    assert!(NO_PROCESS_TABLE.contains("/bin/ps") && NO_PROCESS_TABLE.contains("/usr/bin/ps"));
}

/// #1692 item 5 (mutant M6): `run_ps` itself waits for the reader at least `HAND_OVER` past the deadline. `ps` prints the
/// table and exits 50 ms before the 1 s deadline, but a child of it holds the pipe until 25 ms after the deadline: the
/// reader ends after the deadline, within the 100 ms hand-over. `recv_output` alone is pinned above; this pins the call in
/// `run_ps`.
///
/// #2631: both moments are set by this test, from one clock read just before the call, by opening and closing two FIFOs
/// that the stand-in waits on. The stand-in used to `sleep 0.95` and poll `kill -0` every 10 ms, which a busy machine
/// stretched past the 50 ms of slack (its own start alone could). Now a slow start of the stand-in has the whole second
/// to spare. What is left is the wake-up of two sleeping threads (25 ms either way). The deadline is never earlier than
/// the start plus the timeout, so a release before it (a spawn that took 25 ms) only makes the run pass without telling
/// the mutant from the code; a run that a busy machine spoiled the other way is tried again (the mutant fails every
/// time). The releasing threads are not joined: when the stand-in never started they wait for ever on a FIFO, and the
/// test must not.
#[test]
fn run_ps_gives_a_ps_that_exited_cleanly_the_hand_over_to_finish_its_output() {
    let d = dir("hand-over-run");
    fs_write(&d.join("t"), TABLE);
    let timeout = Duration::from_secs(1);
    let limits = Limits {
        timeout,
        cap: 1 << 20,
    };
    let mkfifo = |path: &std::path::Path| {
        let c = std::ffi::CString::new(path.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0, "mkfifo");
    };
    // opens the write end of `fifo` at `at` (it meets the stand-in's open of the read end) and closes it (end of file)
    let release = |fifo: PathBuf, at: Instant| {
        std::thread::spawn(move || {
            std::thread::sleep(at.saturating_duration_since(Instant::now()));
            drop(std::fs::OpenOptions::new().write(true).open(&fifo));
        });
    };
    let got = (0..5)
        .find_map(|attempt| {
            let (exit, hold) = (
                d.join(format!("exit{attempt}")),
                d.join(format!("hold{attempt}")),
            );
            mkfifo(&exit);
            mkfifo(&hold);
            let ps = fake_ps(&d, &hand_over_script(&hold, &d.join("t"), &exit));
            let program = ps.program.as_deref().unwrap();
            let start = Instant::now();
            release(exit, start + timeout - Duration::from_millis(50));
            release(hold, start + timeout + Duration::from_millis(25));
            run_ps(program, &ps.pre_args, &["-A"], limits)
        })
        .expect("no run of five was given the hand-over");
    assert_eq!(got, TABLE);
}

/// #1692 item 5 (mutant M5): `run_ps` is bounded by `MAX_LIVE_READERS` (the gated tests pick their own bound, so a `run_ps`
/// passing `usize::MAX` survived). The test takes every slot of the process-wide `LIVE_READERS` for the length of one call
/// and gives them back at once (also on a panic). A refused run returns before it starts anything, so the window is a few
/// microseconds and spawns no child; the mutant is not refused, starts the fake `ps` and gets a table.
#[test]
fn run_ps_refuses_a_run_when_the_production_reader_slots_are_all_taken() {
    struct Taken(usize);
    impl Drop for Taken {
        fn drop(&mut self) {
            LIVE_READERS.fetch_sub(self.0, Ordering::SeqCst);
        }
    }
    assert_eq!(MAX_LIVE_READERS, 16);
    let d = dir("production-bound");
    fs_write(&d.join("t"), TABLE);
    let ps = fake_ps(&d, &format!("cat '{}'\n", d.join("t").display()));
    let program = ps.program.as_deref().unwrap();
    let got = {
        let _taken = Taken(MAX_LIVE_READERS);
        LIVE_READERS.fetch_add(MAX_LIVE_READERS, Ordering::SeqCst);
        run_ps(program, &ps.pre_args, &["-A"], LIMITS)
    };
    assert_eq!(got, None, "a run at the bound must be refused");
}

/// Set for the copy of this test program that runs the hand-over stand-in for the test below to kill.
const ORPHAN_DIR: &str = "KLATCH_TEST_ORPHAN_DIR";

/// The process the next test kills: it starts the hand-over stand-in on FIFOs nothing ever opens and waits on it.
#[test]
fn orphan_parent_of_the_hand_over_stand_in() {
    let Some(d) = std::env::var_os(ORPHAN_DIR).map(PathBuf::from) else {
        return;
    };
    let (exit, hold) = (d.join("exit"), d.join("hold"));
    for fifo in [&exit, &hold] {
        let c = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0, "mkfifo");
    }
    let body = format!(
        "echo $$ > '{}'\n{}",
        d.join("pid").display(),
        hand_over_script(&hold, &d.join("t"), &exit)
    );
    let ps = fake_ps(&d, &body);
    let _ = std::process::Command::new("/bin/sh")
        .args(&ps.pre_args)
        .stdout(std::process::Stdio::null())
        .status();
}

/// #2939: a test process that is killed leaves no stand-in behind. Every process the stand-in started is in its
/// process group, so an empty group means all of them are gone.
#[test]
fn the_hand_over_stand_in_gives_up_when_its_test_process_is_killed() {
    use std::os::unix::process::CommandExt;
    let d = dir("orphan");
    fs_write(&d.join("t"), TABLE);
    let module = module_path!().split_once("::").unwrap().1;
    let mut parent = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            &format!("{module}::orphan_parent_of_the_hand_over_stand_in"),
        ])
        .env(ORPHAN_DIR, d.join("t").parent().unwrap())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .process_group(0)
        .spawn()
        .unwrap();
    let group = -(parent.id() as i32);
    let until = Instant::now() + Duration::from_secs(20);
    let pid_written = || std::fs::read_to_string(d.join("pid")).is_ok_and(|s| s.ends_with('\n'));
    while !pid_written() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(10));
    }
    let started = pid_written();
    parent.kill().unwrap();
    parent.wait().unwrap();
    let until = Instant::now() + Duration::from_secs(10);
    // SAFETY: signal 0 to a process group this test made only asks whether it has a member.
    while unsafe { libc::kill(group, 0) } == 0 && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
    let left = unsafe { libc::kill(group, 0) } == 0;
    if left {
        unsafe { libc::kill(group, libc::SIGKILL) };
    }
    assert!(started, "the stand-in never started");
    assert!(!left, "the stand-in outlived its test process");
}

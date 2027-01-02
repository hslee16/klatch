//! One read of the whole process table (#1569), through a `ps` found at a fixed absolute path (#1568).
//!
//! `ps` is never looked up through `PATH`: a `ps` earlier on `PATH` would answer every liveness and walk question. The
//! program is the first regular executable of `PS_CANDIDATES`; with none, there is no process table and every answer is
//! "unknown", never a fall back to `PATH`. The child gets a cleared environment (only `TZ=UTC` and `LC_ALL=C`), reads
//! at most `Limits::cap` bytes of output, and is killed when it has not finished within `Limits::timeout`; a run that
//! fails, times out, overflows or prints a row that does not parse is an unreadable table, never a partial one.

use crate::harness::process::{Lookup, PID_LIMIT, ProcInfo, ProcessTable, squash};
use std::collections::HashMap;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

/// Where `ps` may be, in order: macOS has it in `/bin`, Linux in `/bin` or `/usr/bin`.
#[doc(hidden)]
pub const PS_CANDIDATES: [&str; 2] = ["/bin/ps", "/usr/bin/ps"];

/// What one `ps` run may cost.
#[derive(Clone, Copy)]
pub(crate) struct Limits {
    pub timeout: Duration,
    /// The most bytes of output read; a run that prints more is unreadable.
    pub cap: usize,
}

/// A real table is well under a megabyte (a few hundred bytes per process, thousands of processes); `ps` answers in
/// milliseconds.
pub(crate) const LIMITS: Limits = Limits {
    timeout: Duration::from_secs(5),
    cap: 16 * 1024 * 1024,
};

/// How often a running `ps` is looked at while waiting for it.
const POLL: Duration = Duration::from_millis(5);

/// The first of `candidates` that is an absolute path to a regular file anyone may execute. `None` for none: a bare name
/// (which would be looked up through `PATH`) is never accepted.
pub(crate) fn fixed_ps_in(candidates: &[&str]) -> Option<PathBuf> {
    candidates
        .iter()
        .map(Path::new)
        .filter(|p| p.is_absolute())
        .find(|p| {
            std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
        .map(Path::to_path_buf)
}

/// Run `program` with `pre` and `args`, and return what it printed on standard output as text. `None` when it cannot
/// start, does not finish within the timeout (it is killed), prints more than the cap, exits unsuccessfully or prints
/// something that is not text. The environment is cleared: `TZ=UTC` (the registry records start times in UTC) and
/// `LC_ALL=C` (a fixed `lstart` format) are all the child sees.
pub(crate) fn run_ps(
    program: &Path,
    pre: &[String],
    args: &[&str],
    limits: Limits,
) -> Option<String> {
    run_ps_gated(program, pre, args, limits, &LIVE_READERS, MAX_LIVE_READERS)
}

/// Reader threads that outlived their run (one per run, ending when the pipe closes). A descendant of `ps` that holds the
/// pipe open keeps its reader, and its descriptor, alive, so the count is bounded (#1662).
static LIVE_READERS: AtomicUsize = AtomicUsize::new(0);

/// The most reader threads alive at once; past it a run is refused (an unreadable table, never a partial one) instead of
/// adding a thread and a descriptor. A real `ps` closes its pipe within milliseconds, so this is never reached.
const MAX_LIVE_READERS: usize = 16;

/// How long a `ps` that exited successfully is given for its reader to hand over what it read, even when the deadline
/// has passed in the meantime (the reader is a separate thread that may not have run yet).
const HAND_OVER: Duration = Duration::from_millis(100);

/// The output the reader thread sends, waited for until `deadline` but for at least `HAND_OVER`.
fn recv_output(receiver: &Receiver<Vec<u8>>, deadline: Instant) -> Option<Vec<u8>> {
    let left = deadline.saturating_duration_since(Instant::now());
    receiver.recv_timeout(left.max(HAND_OVER)).ok()
}

/// `run_ps` with the reader count and its bound given.
pub(crate) fn run_ps_gated(
    program: &Path,
    pre: &[String],
    args: &[&str],
    limits: Limits,
    live: &'static AtomicUsize,
    max_live: usize,
) -> Option<String> {
    if live.load(Ordering::SeqCst) >= max_live {
        return None;
    }
    let slot = Slot::new(live);
    let _run = RunGuard(slot.clone());
    let mut child = Command::new(program)
        .args(pre)
        .args(args)
        .env_clear()
        .env("TZ", "UTC")
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let stdout = child.stdout.take()?;
    let cap = limits.cap;
    let (sender, receiver) = std::sync::mpsc::channel();
    slot.reader_starts();
    // detached: when a descendant of `ps` keeps the pipe open past the deadline the thread is left to end with it
    std::thread::spawn(move || {
        let _reader = ReaderGuard(slot);
        let mut out = Vec::new();
        // one byte past the cap tells an overflow from an exact fit; dropping the pipe then ends the child (SIGPIPE)
        let _ = stdout.take(cap as u64 + 1).read_to_end(&mut out);
        let _ = sender.send(out);
    });
    let deadline = Instant::now() + limits.timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(POLL),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    // the output is complete only when the pipe is closed; a child of `ps` that holds it open cannot stretch the timeout
    let status = status?;
    let out = recv_output(&receiver, deadline)?;
    if !status.success() || out.len() > cap {
        return None;
    }
    // another program's name or arguments may hold any byte: one bad one must not blank the whole table (#3516)
    Some(String::from_utf8_lossy(&out).into_owned())
}

/// One run's reader slot. The count `live` holds only readers that outlive their run (a descendant of `ps` keeps the
/// pipe open): a reader still working for a run in flight is not counted, so parallel healthy runs are never refused
/// (#1692). `(run_done, reader_done)` decides who gives the slot, under one lock so neither side misses the other.
#[derive(Clone)]
struct Slot(std::sync::Arc<(&'static AtomicUsize, std::sync::Mutex<(bool, bool)>)>);

impl Slot {
    fn new(live: &'static AtomicUsize) -> Self {
        Slot(std::sync::Arc::new((
            live,
            std::sync::Mutex::new((false, true)),
        )))
    }
}

impl Slot {
    /// A reader thread now exists (before this, a run that fails to start leaves nothing to count).
    fn reader_starts(&self) {
        self.0.1.lock().unwrap_or_else(|e| e.into_inner()).1 = false;
    }
}

/// Dropped when the run returns: a reader that is still alive is now a leaked one and takes a slot.
struct RunGuard(Slot);

impl Drop for RunGuard {
    fn drop(&mut self) {
        let (live, state) = &*(self.0).0;
        let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
        st.0 = true;
        if !st.1 {
            live.fetch_add(1, Ordering::SeqCst);
        }
    }
}

/// Dropped when the reader thread ends: if its run already returned it held a slot, which is given back.
struct ReaderGuard(Slot);

impl Drop for ReaderGuard {
    fn drop(&mut self) {
        let (live, state) = &*(self.0).0;
        let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
        st.1 = true;
        if st.0 {
            live.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

/// The table `ps -A -o pid=,ppid=,lstart=,comm=` printed: one process per line, the start time as five words
/// (`Fri Nov  6 03:04:05 2026`) and the program name the rest of the line (it may hold spaces), whitespace collapsed
/// as a read of each field alone would have it. A row with no program name is left out (that pid is missing). `None` when there is no row, any row does not parse or a pid has two rows.
pub(crate) fn parse_table(text: &str) -> Option<HashMap<u32, ProcInfo>> {
    let mut table = HashMap::new();
    let mut seen = std::collections::HashSet::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let words: Vec<&str> = line.split_whitespace().collect();
        if words.len() < 7 {
            return None;
        }
        let (pid, ppid) = (words[0].parse().ok()?, words[1].parse().ok()?);
        if !seen.insert(pid) {
            // two rows for one pid: which one is true is not knowable, so the table is not believed (#1629)
            return None;
        }
        let command = words[7..].join(" ");
        if command.is_empty() {
            // `ps -o comm=` for this pid printed nothing: the per-pid read called such a process missing
            continue;
        }
        let start_utc = squash(&words[2..7].join(" "));
        table.insert(
            pid,
            ProcInfo {
                ppid,
                start_utc,
                command,
            },
        );
    }
    (!table.is_empty()).then_some(table)
}

/// The process table as it was at one moment. `None` inside means it could not be read.
pub(crate) struct Snapshot(pub(crate) Option<HashMap<u32, ProcInfo>>);

impl ProcessTable for Snapshot {
    fn lookup(&self, pid: u32) -> Lookup {
        match &self.0 {
            None => Lookup::Unreadable,
            Some(table) => table
                .get(&pid)
                .cloned()
                .map_or(Lookup::Missing, Lookup::Found),
        }
    }

    fn start_ticks(&self, pid: u32) -> Option<u64> {
        crate::harness::proc_stat::read_start_ticks(pid)
    }

    fn pids(&self) -> Option<std::collections::HashSet<u32>> {
        self.0.as_ref().map(|t| t.keys().copied().collect())
    }
}

/// The variable that must be set, besides `KLATCH_TEST_PS`, for the stand-in to be read (the way `KLATCH_TEST_SHORT_LIMITS`
/// is a second condition on a debug build): a debug binary a person runs for real never reads `KLATCH_TEST_PS` by default.
#[cfg(any(debug_assertions, test))]
pub(crate) const SEAMS_VAR: &str = "KLATCH_TEST_SEAMS";

/// The stand-in `ps` named by `ps_var` when `seams` is set too and the value is an absolute path.
#[cfg(any(debug_assertions, test))]
fn test_program_from(
    ps_var: Option<std::ffi::OsString>,
    seams: Option<std::ffi::OsString>,
) -> Option<PathBuf> {
    seams?;
    ps_var.map(PathBuf::from).filter(|p| p.is_absolute())
}

/// A `ps` stand-in named by `KLATCH_TEST_PS`, so an integration test can count or fake the calls (it cannot put a `ps` on
/// PATH any more, #1568). Only in a build with debug assertions, and only with `KLATCH_TEST_SEAMS` set as well: a release
/// build has no such variable, and the value must be an absolute path.
#[cfg(debug_assertions)]
fn test_program() -> Option<PathBuf> {
    test_program_from(
        std::env::var_os("KLATCH_TEST_PS"),
        std::env::var_os(SEAMS_VAR),
    )
}

#[cfg(not(debug_assertions))]
fn test_program() -> Option<PathBuf> {
    None
}

/// What doctor says when no `ps` is at a fixed place (NixOS, Guix): every identity check then fails closed.
pub const NO_PROCESS_TABLE: &str = "process table: no ps at /bin/ps or /usr/bin/ps, so no session can be verified (klatch never searches PATH for ps)";

/// `NO_PROCESS_TABLE` when none of `candidates` is a usable `ps`, else `None`.
pub(crate) fn no_process_table_notice(candidates: &[&str]) -> Option<&'static str> {
    fixed_ps_in(candidates)
        .is_none()
        .then_some(NO_PROCESS_TABLE)
}

/// `NO_PROCESS_TABLE` when this system has no fixed `ps`.
pub fn process_table_notice() -> Option<&'static str> {
    process_table_notice_in(&PS_CANDIDATES)
}

/// `NO_PROCESS_TABLE` when none of `candidates` is a usable `ps` (a seam for a caller that is tested without a machine
/// that lacks `ps`).
#[doc(hidden)]
pub fn process_table_notice_in(candidates: &[&str]) -> Option<&'static str> {
    no_process_table_notice(candidates)
}

/// The process table read by running `program` (`pre` first among its arguments, for tests).
pub(crate) struct PsAt {
    pub program: Option<PathBuf>,
    pub pre_args: Vec<String>,
    pub limits: Limits,
}

impl PsAt {
    /// The real thing: the fixed `ps`, or no process table when there is none.
    pub(crate) fn fixed() -> Self {
        PsAt {
            program: test_program().or_else(|| fixed_ps_in(&PS_CANDIDATES)),
            pre_args: Vec::new(),
            limits: LIMITS,
        }
    }

    /// One run of `ps`, parsed.
    pub(crate) fn snapshot(&self) -> Snapshot {
        let text = self.program.as_deref().and_then(|program| {
            let args = ["-A", "-o", "pid=,ppid=,lstart=,comm="];
            run_ps(program, &self.pre_args, &args, self.limits)
        });
        Snapshot(text.and_then(|t| parse_table(&t)))
    }
}

impl ProcessTable for PsAt {
    fn lookup(&self, pid: u32) -> Lookup {
        if pid > PID_LIMIT {
            return Lookup::Missing;
        }
        self.snapshot().lookup(pid)
    }

    fn start_ticks(&self, pid: u32) -> Option<u64> {
        crate::harness::proc_stat::read_start_ticks(pid)
    }

    fn pin(&self) -> Option<Box<dyn ProcessTable>> {
        Some(Box::new(self.snapshot()))
    }
}

#[cfg(test)]
mod tests;

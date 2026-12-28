//! A failed harness probe turns the feature it guards off, and doctor says why (#482). The one feature that depends
//! on the Claude Code version is the wake watcher (`asyncRewake`). The probe is `claude --version`; every test puts a
//! fake `claude` first on a PATH of its own. A probe that cannot tell (no claude, no version in the answer) turns
//! nothing off.
mod common;

use common::*;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::Instant;

/// A directory holding a `claude` that prints `answer` for `--version`.
fn fake_claude(dir: &Path, answer: &str) -> PathBuf {
    let bin_dir = dir.join("fakebin");
    std::fs::create_dir_all(&bin_dir).unwrap();
    let bin = bin_dir.join("claude");
    std::fs::write(&bin, format!("#!/bin/sh\nprintf '%s\\n' '{answer}'\n")).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    bin_dir
}

fn path_with(first: Option<&Path>) -> String {
    let base = "/usr/bin:/bin";
    first.map_or(base.to_string(), |d| format!("{}:{base}", d.display()))
}

/// The probe's limit for a test that needs `claude` to answer: far above anything a loaded machine takes, so the answer
/// is never raced against the production five seconds (#1866, #1878).
const LONG_PATIENCE_MS: u64 = 120_000;

fn doctor(s: &Setup, claude_dir: Option<&Path>) -> String {
    doctor_within(s, claude_dir, LONG_PATIENCE_MS)
}

/// `doctor` with the probe's limit set by the test seam (`KLATCH_TEST_PROBE_PATIENCE_MS`, which needs
/// `KLATCH_TEST_SEAMS`; both are read by a debug build only).
fn doctor_within(s: &Setup, claude_dir: Option<&Path>, patience_ms: u64) -> String {
    let o = Command::new(env!("CARGO_BIN_EXE_klatch"))
        .env_remove("KLATCH_IDENTITY_FILE")
        .env_clear()
        .current_dir(s.project())
        .env("HOME", s.home())
        .env("KLATCH_KEY_DIR", s.home().join("keys"))
        .env("PATH", path_with(claude_dir))
        .env("KLATCH_TEST_SEAMS", "1")
        .env("KLATCH_TEST_PROBE_PATIENCE_MS", patience_ms.to_string())
        .arg("doctor")
        .output()
        .unwrap();
    out(&o) + &String::from_utf8_lossy(&o.stderr)
}

fn line<'a>(t: &'a str, prefix: &str) -> &'a str {
    t.lines()
        .find(|l| l.contains(prefix))
        .unwrap_or_else(|| panic!("no '{prefix}' line in:\n{t}"))
}

#[test]
fn doctor_says_the_wake_hook_is_off_when_claude_is_older_than_the_floor() {
    let s = Setup::new();
    let dir = fake_claude(&s.home(), "2.0.7 (Claude Code)");
    let t = doctor(&s, Some(&dir));
    let l = line(&t, "harness:");
    assert!(l.starts_with("warn"), "{t}");
    assert!(l.contains("2.0.7") && l.contains("2.1.224"), "{t}");
    assert!(l.contains("turns the wake watcher off"), "{t}");
    assert!(t.contains("fix:") && t.contains("upgrade"), "{t}");
}

#[test]
fn doctor_says_a_wake_hook_can_run_at_or_above_the_floor_without_saying_it_is_on() {
    let s = Setup::new();
    let dir = fake_claude(&s.home(), "2.1.325 (Claude Code)");
    let t = doctor(&s, Some(&dir));
    let l = line(&t, "harness:");
    assert!(l.starts_with("ok"), "{t}");
    assert!(l.contains("2.1.325") && l.contains("2.1.224"), "{t}");
    assert!(
        l.contains("a wake hook can run") && !l.contains("wake hook is on"),
        "support is not installation (#2324): {t}"
    );
}

#[test]
fn doctor_with_no_claude_or_an_unreadable_answer_turns_nothing_off() {
    let s = Setup::new();
    let t = doctor(&s, None);
    let l = line(&t, "harness:");
    assert!(l.starts_with("ok") && l.contains("not on the PATH"), "{t}");

    let dir = fake_claude(&s.home(), "this is not a version");
    let t = doctor(&s, Some(&dir));
    let l = line(&t, "harness:");
    assert!(l.starts_with("warn"), "{t}");
    assert!(
        l.contains("left as it is"),
        "unknown must not turn it off: {t}"
    );
}

/// A directory holding a `claude` that takes `secs` seconds to print a version: the slow child that forces the "no
/// answer in time" branch without waiting for a loaded machine to do it.
fn slow_claude(dir: &Path, secs: u32) -> PathBuf {
    let bin_dir = dir.join("slowbin");
    std::fs::create_dir_all(&bin_dir).unwrap();
    let bin = bin_dir.join("claude");
    std::fs::write(
        &bin,
        format!("#!/bin/sh\nsleep {secs}\nprintf '%s\\n' '2.1.325 (Claude Code)'\n"),
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    bin_dir
}

/// #1866, #1878: a `claude` that is there but slower than the probe's limit is "did not answer in time", never "not
/// on the PATH", and it turns nothing off (the same slow child passes with a limit it fits in). Forced with a tiny limit,
/// so no load is needed to reach the branch.
#[test]
fn a_claude_slower_than_the_limit_is_a_late_answer_not_a_missing_claude() {
    let s = Setup::new();
    let dir = slow_claude(&s.home(), 2);
    let t = doctor_within(&s, Some(&dir), 100);
    let l = line(&t, "harness:");
    assert!(l.starts_with("ok"), "{t}");
    assert!(l.contains("did not answer within 100 ms"), "{t}");
    assert!(!l.contains("not on the PATH"), "{t}");
    assert!(l.contains("left as it is"), "{t}");

    let t = doctor(&s, Some(&dir));
    let l = line(&t, "harness:");
    assert!(l.starts_with("ok") && l.contains("2.1.325"), "{t}");
}

/// #1866, #1878: a `claude` that is slow to start still answers under the test's long limit, so the tests that need an
/// answer do not depend on the machine being quick.
#[test]
fn a_slow_to_start_claude_still_answers_under_the_test_limit() {
    let s = Setup::new();
    let dir = slow_claude(&s.home(), 1);
    let t = doctor(&s, Some(&dir));
    let l = line(&t, "harness:");
    assert!(l.starts_with("ok") && l.contains("inbox wake"), "{t}");
}

/// #1866, #1878: a probe with no answer says which kind of no answer it was, and an answer that never came is never
/// told as "not on the PATH" when claude is there.
#[test]
fn doctor_says_why_claude_gave_no_answer() {
    let s = Setup::new();
    let t = doctor(&s, None);
    assert!(
        line(&t, "harness:").contains("claude is not on the PATH"),
        "{t}"
    );

    let dir = s.home().join("failing");
    std::fs::create_dir_all(&dir).unwrap();
    let bin = dir.join("claude");
    std::fs::write(&bin, "#!/bin/sh\nexit 3\n").unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    let t = doctor(&s, Some(&dir));
    let l = line(&t, "harness:");
    assert!(
        l.contains("could not be run") && l.contains("exited") && !l.contains("not on the PATH"),
        "{t}"
    );
    assert!(
        l.contains("left as it is"),
        "unknown must not turn it off: {t}"
    );
}

/// Linux refuses to run a file that a process holds open for writing (ETXTBSY), as a sibling's fork does for an instant
/// after a script is written and an updater does for longer. The probe waits that out instead of reading it as
/// unknown. macOS does not refuse, so this runs on Linux only.
#[cfg(target_os = "linux")]
#[test]
fn doctor_waits_out_a_claude_that_is_busy_for_a_moment() {
    let s = Setup::new();
    let dir = fake_claude(&s.home(), "2.1.325 (Claude Code)");
    let held = std::fs::OpenOptions::new()
        .write(true)
        .open(dir.join("claude"))
        .unwrap();
    let release = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(400));
        drop(held);
    });
    let t = doctor(&s, Some(&dir));
    release.join().unwrap();
    let l = line(&t, "harness:");
    assert!(l.starts_with("ok") && l.contains("2.1.325"), "{t}");
}

/// Run `klatch wake --timeout 6` as `bob` with `claude_dir` first on the PATH.
fn wake(h: &Home, claude_dir: Option<&Path>) -> (Output, f64) {
    let started = Instant::now();
    let o = Command::new(env!("CARGO_BIN_EXE_klatch"))
        .env_remove("KLATCH_IDENTITY_FILE")
        .env("KLATCH_HOME", &h.0)
        .env("KLATCH_KEY_DIR", h.0.join("keys"))
        .env("KLATCH_NAME", "bob")
        .env("PATH", path_with(claude_dir))
        .args(["wake", "--timeout", "6"])
        .output()
        .unwrap();
    (o, started.elapsed().as_secs_f64())
}

fn with_unread() -> Home {
    let h = Home::new();
    h.ok("bob", &["join", "r"]);
    h.ok("alice", &["join", "r"]);
    h.ok("alice", &["post", "r", "hello @bob"]);
    h
}

#[test]
fn the_wake_watcher_exits_at_once_and_quietly_when_claude_is_too_old() {
    let h = with_unread();
    let dir = fake_claude(&h.0, "2.0.7 (Claude Code)");
    let (o, secs) = wake(&h, Some(&dir));
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    assert!(secs < 5.0, "it watched for {secs}s");
    let e = String::from_utf8_lossy(&o.stderr);
    assert!(
        e.contains("turns its wake watcher off") && e.contains("2.0.7"),
        "{e}"
    );
    assert!(!e.contains("unread"), "no wake pointer: {e}");
}

#[test]
fn the_wake_watcher_still_wakes_on_a_supported_claude_and_when_the_probe_cannot_tell() {
    let h = with_unread();
    let dir = fake_claude(&h.0, "2.1.325 (Claude Code)");
    let (o, _) = wake(&h, Some(&dir));
    assert_eq!(
        o.status.code(),
        Some(2),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );

    let h = with_unread();
    let (o, _) = wake(&h, None);
    assert_eq!(
        o.status.code(),
        Some(2),
        "no claude on the path must not turn it off"
    );
}

/// A directory holding a `claude` that is slow on its first run only (it leaves a marker, then sleeps `secs` seconds) and
/// answers at once after that: a probe that is slow once.
fn slow_once_claude(dir: &Path, secs: u32) -> PathBuf {
    let bin_dir = dir.join("slowoncebin");
    std::fs::create_dir_all(&bin_dir).unwrap();
    let bin = bin_dir.join("claude");
    let marker = dir.join("slow-once-marker");
    std::fs::write(
        &bin,
        format!(
            "#!/bin/sh\nif [ ! -e '{m}' ]; then : > '{m}'; sleep {secs}; fi\nprintf '%s\\n' '2.1.325 (Claude Code)'\n",
            m = marker.display()
        ),
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    bin_dir
}

/// Owner decision 2026-12-05 (#1866, #1878): a probe that gets no answer is tried once more. A `claude` that is slow
/// once (longer than the 5 second limit) and answers the second time is read as 2.1.325, and doctor finishes within the
/// bound of two limits and a pause (10.05 seconds, plus the process start). The limit leaves a loaded machine time to
/// write the marker before the first run is killed (#2385).
#[test]
fn a_claude_slow_once_is_asked_again_and_answers() {
    let s = Setup::new();
    let dir = slow_once_claude(&s.home(), 20);
    let started = Instant::now();
    let t = doctor_within(&s, Some(&dir), 5000);
    let l = line(&t, "harness:");
    assert!(l.starts_with("ok") && l.contains("2.1.325"), "{t}");
    assert!(
        started.elapsed() < std::time::Duration::from_secs(30),
        "far inside any bound that is not two limits: {:?}",
        started.elapsed()
    );
}

/// How long the stuck `claude` below sleeps. A doctor that waited for even one of its runs takes at least this long, so
/// "finished sooner than this" is the proof that no try was waited for, with room for any load a test run survives.
const STUCK_SECS: u64 = 120;

/// A `claude` that never answers while a test runs: each run notes its arguments and process id in a log, then sleeps
/// (`exec`, so that id is the sleeper's). Dropping it kills the sleepers.
struct StuckClaude {
    bin_dir: PathBuf,
    log: PathBuf,
}

impl StuckClaude {
    fn new(dir: &Path) -> Self {
        let bin_dir = dir.join("stuckbin");
        std::fs::create_dir_all(&bin_dir).unwrap();
        let bin = bin_dir.join("claude");
        let log = dir.join("stuck-runs");
        std::fs::write(
            &bin,
            format!(
                "#!/bin/sh\nprintf '%s %s\\n' \"$$\" \"$*\" >> '{}'\nexec sleep {STUCK_SECS}\n",
                log.display()
            ),
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        StuckClaude { bin_dir, log }
    }

    /// One `(pid, arguments)` for each run so far.
    fn runs(&self) -> Vec<(String, String)> {
        std::fs::read_to_string(&self.log)
            .unwrap_or_default()
            .lines()
            .filter_map(|l| l.split_once(' '))
            .map(|(pid, args)| (pid.to_string(), args.to_string()))
            .collect()
    }
}

impl Drop for StuckClaude {
    fn drop(&mut self) {
        for (pid, _) in self.runs() {
            let _ = Command::new("kill").args(["-9", &pid]).output();
        }
    }
}

/// A `claude` that is slow both times is refused with the existing reason, which names the configured limit. The bound
/// is two tries, neither waited for: the stuck `claude` is run exactly twice (never a third time), and doctor is back
/// before one run of it could have ended. Neither run is left behind: each was killed and reaped before doctor answered
/// (#2385). The limit is long enough that a loaded machine runs the script's first lines before the try is killed. No
/// tight wall-clock bound, which a loaded machine failed (#2314); that the
/// total is two limits and the pause is pinned by the unit test of `probe_bound`.
#[test]
fn a_claude_slow_twice_is_refused_with_the_reason_within_the_bound() {
    let s = Setup::new();
    let claude = StuckClaude::new(&s.home());
    let started = Instant::now();
    let t = doctor_within(&s, Some(&claude.bin_dir), 5000);
    let took = started.elapsed();
    let l = line(&t, "harness:");
    assert!(l.contains("did not answer within 5 seconds"), "{t}");
    assert!(l.contains("left as it is"), "{t}");
    assert!(
        took < std::time::Duration::from_secs(STUCK_SECS),
        "doctor waited for a claude that was past the limit: {took:?}"
    );
    let runs = claude.runs();
    let args: Vec<&str> = runs.iter().map(|(_, args)| args.as_str()).collect();
    assert_eq!(args, ["--version", "--version"], "one retry, no more: {t}");
    for (pid, _) in &runs {
        let alive = Command::new("kill").args(["-0", pid]).output().unwrap();
        assert!(
            !alive.status.success(),
            "the claude the probe gave up on (pid {pid}) is still running"
        );
    }
}

/// #2385: something the `claude` on the path started keeps the output pipe open after it ended. The try still ends at
/// its limit, so doctor answers instead of waiting for it.
#[test]
fn a_pipe_held_open_after_claude_ended_does_not_stretch_the_limit() {
    let s = Setup::new();
    let dir = s.home().join("heldbin");
    std::fs::create_dir_all(&dir).unwrap();
    let claude = dir.join("claude");
    let held = s.home().join("held-pids");
    std::fs::write(
        &claude,
        format!(
            "#!/bin/sh\nsleep {STUCK_SECS} &\necho $! >> '{}'\nprintf '%s\\n' '2.1.325 (Claude Code)'\n",
            held.display()
        ),
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
    let started = Instant::now();
    let t = doctor_within(&s, Some(&dir), 5000);
    let took = started.elapsed();
    for pid in std::fs::read_to_string(&held).unwrap().lines() {
        let _ = Command::new("kill").args(["-9", pid]).output();
    }
    assert!(
        line(&t, "harness:").contains("did not answer within 5 seconds"),
        "{t}"
    );
    assert!(took.as_secs() < STUCK_SECS, "{took:?}");
}

/// Whether process `pid` is gone, asked of `sh` (`kill -0`), polled for up to three seconds.
fn gone_soon(pid: &str) -> bool {
    for _ in 0..30 {
        let alive = Command::new("sh")
            .arg("-c")
            .arg(format!("kill -0 {pid} 2>/dev/null"))
            .status()
            .unwrap()
            .success();
        if !alive {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    false
}

/// #2554: a `claude` that is a wrapper script and runs the real program as a subprocess (no `exec`). The probe is
/// stopped at its limit and the subprocess goes with it, because the probe's child is a process group of its own and the
/// group is killed.
#[test]
fn a_subprocess_of_a_wrapper_claude_is_killed_when_the_probe_runs_out_of_time() {
    let s = Setup::new();
    let dir = s.home().join("wrapperbin");
    std::fs::create_dir_all(&dir).unwrap();
    let claude = dir.join("claude");
    let pids = s.home().join("wrapper-pids");
    std::fs::write(
        &claude,
        format!(
            "#!/bin/sh\nsleep 20 &\necho $! >> '{}'\nwait\nprintf '%s\\n' '2.1.325 (Claude Code)'\n",
            pids.display()
        ),
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
    let started = Instant::now();
    let t = doctor_within(&s, Some(&dir), 1000);
    let took = started.elapsed();
    assert!(
        line(&t, "harness:").contains("did not answer within 1 second"),
        "{t}"
    );
    assert!(took.as_secs() < 5, "{took:?}");
    let text = std::fs::read_to_string(&pids).unwrap();
    assert!(text.lines().count() >= 1, "no subprocess was started");
    for pid in text.lines() {
        assert!(gone_soon(pid), "subprocess {pid} outlived the probe");
    }
}

/// #2554: the same when the wrapper itself ended and its subprocess holds the output pipe past the limit.
#[test]
fn a_subprocess_holding_the_pipe_after_a_wrapper_claude_ended_is_killed_at_the_limit() {
    let s = Setup::new();
    let dir = s.home().join("wrapperbin2");
    std::fs::create_dir_all(&dir).unwrap();
    let claude = dir.join("claude");
    let pids = s.home().join("wrapper2-pids");
    std::fs::write(
        &claude,
        format!(
            "#!/bin/sh\nsleep 20 &\necho $! >> '{}'\nprintf '%s\\n' '2.1.325 (Claude Code)'\n",
            pids.display()
        ),
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
    let t = doctor_within(&s, Some(&dir), 1000);
    assert!(
        line(&t, "harness:").contains("did not answer within 1 second"),
        "{t}"
    );
    for pid in std::fs::read_to_string(&pids).unwrap().lines() {
        assert!(gone_soon(pid), "subprocess {pid} outlived the probe");
    }
}

/// #2554: a well-behaved `claude` still answers now that the probe runs it in a group of its own.
#[test]
fn a_well_behaved_claude_still_answers_in_its_own_process_group() {
    let s = Setup::new();
    let dir = fake_claude(&s.home(), "2.1.325 (Claude Code)");
    let t = doctor(&s, Some(&dir));
    assert!(line(&t, "harness:").starts_with("ok"), "{t}");
}

/// The inbox wake has its own, lower floor (2.1.224, checked at `init`): the retired watcher's `asyncRewake` floor
/// does not turn it off.
#[test]
fn the_inbox_wake_is_not_turned_off_by_the_retired_watchers_floor() {
    let h = with_unread();
    let dir = fake_claude(&h.0, "2.1.250 (Claude Code)");
    let o = Command::new(env!("CARGO_BIN_EXE_klatch"))
        .env_remove("KLATCH_IDENTITY_FILE")
        .env_remove("CLAUDE_CODE_MESSAGING_SOCKET")
        .env("KLATCH_HOME", &h.0)
        .env("KLATCH_KEY_DIR", h.0.join("keys"))
        .env("KLATCH_NAME", "bob")
        .env("PATH", path_with(Some(&dir)))
        .args(["wake", "--inbox", "--timeout", "2"])
        .output()
        .unwrap();
    let e = String::from_utf8_lossy(&o.stderr);
    // it got as far as looking for the session's inbox, which this test does not give it
    assert!(!o.status.success(), "{e}");
    assert!(e.contains("CLAUDE_CODE_MESSAGING_SOCKET is not set"), "{e}");
}

/// #3302: a Claude Code between the two floors can run the inbox wake, so `doctor` does not call its wake off.
#[test]
fn doctor_does_not_judge_wake_by_the_retired_watchers_floor() {
    let s = Setup::new();
    let dir = fake_claude(&s.home(), "2.1.250 (Claude Code)");
    let t = doctor(&s, Some(&dir));
    let l = line(&t, "harness:");
    assert!(l.starts_with("ok"), "{t}");
    assert!(l.contains("2.1.250") && !l.contains("2.1.319"), "{t}");
}

/// A retired `asyncRewake` watcher that an older klatch installed keeps its own floor.
#[test]
fn the_retired_watcher_keeps_its_own_floor() {
    let h = with_unread();
    let dir = fake_claude(&h.0, "2.1.250 (Claude Code)");
    let o = Command::new(env!("CARGO_BIN_EXE_klatch"))
        .env_remove("KLATCH_IDENTITY_FILE")
        .env("KLATCH_HOME", &h.0)
        .env("KLATCH_KEY_DIR", h.0.join("keys"))
        .env("KLATCH_NAME", "bob")
        .env("PATH", path_with(Some(&dir)))
        .args(["wake", "--timeout", "2"])
        .output()
        .unwrap();
    let e = String::from_utf8_lossy(&o.stderr);
    assert!(o.status.success(), "{e}");
    assert!(o.stdout.is_empty(), "{o:?}");
    assert!(e.contains("2.1.250") && e.contains("2.1.319"), "{e}");
}

//! What the coding agent on this machine supports, found by asking it (#482, DESIGN D9 "a version probe gates the
//! feature"). The one feature that depends on the harness version today is the wake watcher: it relies on a hook
//! flag, `asyncRewake`, which a Claude Code too old to have it ignores. A probe that says the harness is too old
//! turns the watcher off and `klatch doctor` says why; a probe that cannot tell (no `claude` on the path, an answer
//! that is not a version) turns nothing off, since "unknown" is never "unsupported" (the rule of the liveness probe).
//! Nothing is written. No environment is read, except that a debug build with `KLATCH_TEST_SEAMS` set reads the probe's
//! time limit (`KLATCH_TEST_PROBE_PATIENCE_MS`), so a test fixes the limit instead of racing the production one (#1866).

use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// A harness version, compared field by field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub u64, pub u64, pub u64);

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

/// The oldest Claude Code with the session inbox socket, which the inbox wake writes to (#3168): the floor `klatch
/// doctor` and the harness negotiation judge wake by (#3302).
pub const INBOX_WAKE_FLOOR: Version = Version(2, 1, 224);

/// The oldest Claude Code on which `asyncRewake` was seen to wake an idle session (RESEARCH-NOTES 47.3 ran 2.1.319
/// to 2.1.325). An older one may work too; nothing there was measured, so the retired watcher that an older klatch
/// installed is not trusted on it.
pub const ASYNC_REWAKE_FLOOR: Version = Version(2, 1, 319);

/// How long `claude --version` may take.
const PATIENCE: Duration = Duration::from_secs(5);

/// The variable that sets the probe's time limit in milliseconds, read only by a build with debug assertions and only
/// with `KLATCH_TEST_SEAMS` set as well (the rule of the other test seams): a release build never reads it. A test that
/// needs the probe to answer sets it long, so a loaded machine cannot turn a present `claude` into "no answer" (#1866,
/// #1878); a test of the "no answer in time" branch sets it tiny and uses a slow `claude`, so the branch is forced
/// instead of waited for.
#[cfg(debug_assertions)]
pub const PATIENCE_VAR: &str = "KLATCH_TEST_PROBE_PATIENCE_MS";

/// `PATIENCE`, or the limit the test seam names: `ms` counts when `seams` is set and `ms` is a whole number of
/// milliseconds above zero.
#[cfg(any(debug_assertions, test))]
fn patience_from(ms: Option<std::ffi::OsString>, seams: Option<std::ffi::OsString>) -> Duration {
    seams
        .and(ms)
        .and_then(|v| v.to_str().and_then(|t| t.parse::<u64>().ok()))
        .filter(|ms| *ms > 0)
        .map_or(PATIENCE, Duration::from_millis)
}

#[cfg(debug_assertions)]
fn patience() -> Duration {
    patience_from(
        std::env::var_os(PATIENCE_VAR),
        std::env::var_os(crate::harness::ps_snapshot::SEAMS_VAR),
    )
}

#[cfg(not(debug_assertions))]
fn patience() -> Duration {
    PATIENCE
}

/// A limit in words: whole seconds, or milliseconds below one second.
fn said(limit: Duration) -> String {
    if limit.as_millis() >= 1000 && limit.subsec_millis() == 0 {
        format!("{} seconds", limit.as_secs())
    } else {
        format!("{} ms", limit.as_millis())
    }
}

/// The first version-looking word of `text` (`2.1.325 (Claude Code)` gives 2.1.325): three dot separated numbers, the
/// last one may carry a suffix such as `-beta`.
pub fn parse_version(text: &str) -> Option<Version> {
    text.split_whitespace().find_map(|word| {
        let mut parts = word.trim_start_matches('v').splitn(3, '.');
        let lead = |s: Option<&str>| {
            let s = s?;
            let digits: String = s.chars().take_while(char::is_ascii_digit).collect();
            digits.parse::<u64>().ok().filter(|_| !digits.is_empty())
        };
        let major = lead(parts.next())?;
        let minor = lead(parts.next())?;
        let patch = lead(parts.next())?;
        Some(Version(major, minor, patch))
    })
}

/// Whether the harness can be woken, and why not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Support {
    /// The harness answered with a version at or above the floor.
    Supported(Version),
    /// The harness answered with a version below the floor: the feature is off.
    Unsupported(Version),
    /// The probe could not tell, with the reason. The feature stays on.
    Unknown(String),
}

impl Support {
    /// Why the retired `asyncRewake` watcher may not run: it keeps its own, higher floor. A probe that could not tell
    /// refuses nothing.
    pub fn retired_watcher_refusal(&self) -> Option<String> {
        match self {
            Support::Supported(v) | Support::Unsupported(v) if *v < ASYNC_REWAKE_FLOOR => {
                Some(format!(
                    "the claude on the PATH is {v}, older than {ASYNC_REWAKE_FLOOR}, the oldest on which asyncRewake was measured, so klatch turns its wake watcher off, the retired one an older klatch installed (klatch init --wake-inbox replaces it)"
                ))
            }
            _ => None,
        }
    }

    /// Whether a wake path may run: only a probe that answered "too old" turns it off.
    pub fn wake_enabled(&self) -> bool {
        !matches!(self, Support::Unsupported(_))
    }

    /// One sentence for doctor and for the watcher's own refusal.
    pub fn say(&self) -> String {
        match self {
            Support::Supported(v) => format!(
                "the claude on the PATH is {v}, which has the session inbox the inbox wake needs ({INBOX_WAKE_FLOOR} or later), so a wake hook can run here (this does not say that one is installed)"
            ),
            Support::Unsupported(v) => format!(
                "the claude on the PATH is {v}, older than {INBOX_WAKE_FLOOR}, which the inbox wake needs, so klatch turns the wake watcher off (the other hooks still deliver at the next prompt or tool call; an idle session sees nothing until then)"
            ),
            Support::Unknown(why) => format!("{why}, so the wake hook is left as it is"),
        }
    }
}

/// What the probe's answer (`claude --version` output, or `None` when it did not answer) says about the wake watcher.
pub fn wake_support(answer: Option<&str>) -> Support {
    match answer {
        None => Support::Unknown("claude --version did not answer".into()),
        Some(text) => match parse_version(text) {
            Some(v) if v >= INBOX_WAKE_FLOOR => Support::Supported(v),
            Some(v) => Support::Unsupported(v),
            None => Support::Unknown("claude --version did not print a version".into()),
        },
    }
}

/// What running `claude --version` came to. Each way of not getting an answer is told apart, so a refusal or a doctor
/// line says which one it was: a harness that is missing, one that is stuck or slow, and one that could not be run
/// (the machine out of processes or descriptors, a permission) are different problems, and #1866 and #1878 could not
/// be told apart from "claude is not there" when they happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClaudeProbe {
    /// It ran and exited cleanly; this is what it printed.
    Answered(String),
    /// No `claude` on the path.
    Missing,
    /// It did not answer within the limit.
    Silent,
    /// It was found but did not run to a clean exit: the reason (the error from the system, or the exit status).
    Broken(String),
}

impl ClaudeProbe {
    /// The printed answer, when there was one.
    pub fn answer(&self) -> Option<&str> {
        match self {
            ClaudeProbe::Answered(text) => Some(text),
            _ => None,
        }
    }

    /// One phrase for why there is no answer (for the lines that name it); `None` when there is one.
    pub fn why_not(&self) -> Option<String> {
        match self {
            ClaudeProbe::Answered(_) => None,
            ClaudeProbe::Missing => Some("claude is not on the PATH".into()),
            ClaudeProbe::Silent => Some(format!(
                "claude --version did not answer within {}",
                said(patience())
            )),
            ClaudeProbe::Broken(why) => Some(format!("claude --version could not be run ({why})")),
        }
    }
}

/// Run `claude --version` (no login, no model call, no write) with a time limit. `None` when `claude` is not on the
/// path, did not answer in time or failed to run.
pub fn probe_claude_version() -> Option<String> {
    probe_claude().answer().map(str::to_string)
}

/// `probe_claude_version`, with the reason when there is no answer.
pub fn probe_claude() -> ClaudeProbe {
    probe_with(|| version_of(&mut Command::new("claude"), patience()))
}

/// The pause between the first try and the one retry.
const RETRY_PAUSE: Duration = Duration::from_millis(50);

/// The longest `probe_claude` takes in all: two tries at the probe's limit and the pause between them (#1866, #1878).
/// A caller that waits on the probe (join, doctor) waits no longer than this.
pub fn probe_bound() -> Duration {
    patience() * 2 + RETRY_PAUSE
}

/// Try `attempt`; when it got no answer in a way a second try could change (`Silent`: slow under load, `Broken`: could
/// not be run), try once more after `RETRY_PAUSE`, and report the second result (so the reason text is the existing
/// one). `Missing` is not retried: no second try puts `claude` on the PATH. One retry only, so the total stays within
/// `probe_bound` (owner decision 2026-12-05).
fn probe_with(attempt: impl Fn() -> ClaudeProbe) -> ClaudeProbe {
    match attempt() {
        ClaudeProbe::Silent | ClaudeProbe::Broken(_) => {
            std::thread::sleep(RETRY_PAUSE);
            attempt()
        }
        settled => settled,
    }
}

/// How long `version_of` keeps trying while the program is busy (ETXTBSY), and the pause between tries. Shorter than
/// `PATIENCE`, so a program that stays busy gives up before the probe's own limit does.
const BUSY_LIMIT: Duration = Duration::from_secs(3);
const BUSY_PAUSE: Duration = Duration::from_millis(10);

/// The pause between two looks at whether the child has ended.
const POLL: Duration = Duration::from_millis(10);

/// The most of an answer that is read. A version is a few dozen bytes.
const ANSWER_CAP: u64 = 64 * 1024;

/// Whether a failed spawn is the passing "busy" state and there is still time to try again.
fn worth_retrying(e: &std::io::Error, started: Instant, deadline: Instant) -> bool {
    e.kind() == std::io::ErrorKind::ExecutableFileBusy
        && started.elapsed() < BUSY_LIMIT
        && Instant::now() < deadline
}

/// Start the child, trying again while the program is busy; any other failure is the probe's answer.
fn spawn_retrying(
    claude: &mut Command,
    started: Instant,
    deadline: Instant,
) -> Result<std::process::Child, ClaudeProbe> {
    loop {
        match claude.spawn() {
            Ok(child) => return Ok(child),
            Err(e) if worth_retrying(&e, started, deadline) => std::thread::sleep(BUSY_PAUSE),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(ClaudeProbe::Missing),
            Err(e) => return Err(ClaudeProbe::Broken(e.to_string())),
        }
    }
}

/// Run `claude --version` once, for at most `limit`, and say what came of it. A child that is still running at the
/// limit is killed and reaped before this returns, so a try that got no answer leaves no process behind, in a command
/// that ends or in a daemon that does not (#2385). The child runs in a process group of its own on unix and the group is
/// killed, so what a wrapper script started goes with it (#2554); elsewhere only the child is killed, and the read of
/// its output gives up at the same limit, so what it started cannot stretch it.
///
/// A program that is "busy" (ETXTBSY, `ExecutableFileBusy`: some process holds the file open for writing, as a
/// sibling's fork does for an instant after a script is written, or an updater does while it replaces `claude`; Linux
/// does this, macOS does not) is tried again for up to `BUSY_LIMIT`: that state passes on its own, and giving up on it
/// read a harness that was there as unknown. Any other failure to run is reported at once, with its reason.
fn version_of(claude: &mut Command, limit: Duration) -> ClaudeProbe {
    let started = Instant::now();
    let deadline = started + limit;
    claude
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    // its own process group, so that what a wrapper script started can be killed with it (#2554); the child then gets no
    // terminal Ctrl-C with klatch
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(claude, 0);
    let mut child = match spawn_retrying(claude, started, deadline) {
        Ok(child) => child,
        Err(probe) => return probe,
    };
    let (sender, output) = std::sync::mpsc::channel();
    if let Some(stdout) = child.stdout.take() {
        // detached: when something the child started keeps the pipe open, the thread ends when that does
        std::thread::spawn(move || {
            let mut answer = Vec::new();
            let _ = stdout.take(ANSWER_CAP).read_to_end(&mut answer);
            let _ = sender.send(answer);
        });
    }
    let ended = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(POLL),
            Ok(None) => break Err(ClaudeProbe::Silent),
            Err(e) => break Err(ClaudeProbe::Broken(e.to_string())),
        }
    };
    let status = match ended {
        Ok(status) => status,
        Err(none) => {
            #[cfg(unix)]
            crate::gateway::claude_judge_kill::kill_group(child.id());
            let _ = child.kill();
            let _ = child.wait();
            return none;
        }
    };
    if !status.success() {
        return ClaudeProbe::Broken(format!("it exited with {status}"));
    }
    match output.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        Ok(answer) => ClaudeProbe::Answered(String::from_utf8_lossy(&answer).into_owned()),
        Err(_) => {
            // the child has exited but something it started holds the pipe: the group is still there, and nothing else is in it
            #[cfg(unix)]
            crate::gateway::claude_judge_kill::kill_group(child.id());
            ClaudeProbe::Silent
        }
    }
}

/// What a probe says about the wake watcher: `wake_support` for an answer, and for no answer an `Unknown` that names
/// why there is none.
pub fn wake_support_of(probe: &ClaudeProbe) -> Support {
    match probe.why_not() {
        None => wake_support(probe.answer()),
        Some(why) => Support::Unknown(why),
    }
}

/// The wake watcher's support on this machine: the probe, then its reading.
pub fn wake_support_here() -> Support {
    wake_support_of(&probe_claude())
}

/// How long a process that serves many callers keeps a measured version, so an update of `claude` shows within this.
const KEPT_FOR: Duration = Duration::from_secs(60);

/// The last measured version and when it was measured.
struct Kept(std::sync::Mutex<Option<(Instant, Support)>>);

impl Kept {
    const fn new() -> Kept {
        Kept(std::sync::Mutex::new(None))
    }

    /// The kept reading while it is younger than `keep`, else `probe`'s. Only a measured version is kept: a probe that
    /// could not tell is run again next time. The lock is not held while the probe runs.
    fn support(&self, keep: Duration, probe: impl FnOnce() -> ClaudeProbe) -> Support {
        let lock = || self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, support)) = lock().as_ref()
            && at.elapsed() < keep
        {
            return support.clone();
        }
        let support = wake_support_of(&probe());
        if !matches!(support, Support::Unknown(_)) {
            *lock() = Some((Instant::now(), support.clone()));
        }
        support
    }
}

/// `wake_support_here` for a long-running server (#2385): a measured version is kept for a minute, so joins that come
/// together do not each start `claude --version`. A command that runs once and ends has no use for it.
pub fn wake_support_cached() -> Support {
    static KEPT: Kept = Kept::new();
    KEPT.support(KEPT_FOR, probe_claude)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use crate::store::test_dir::TestDir;

    #[test]
    fn a_version_is_found_in_the_words_claude_prints() {
        assert_eq!(
            parse_version("2.1.325 (Claude Code)"),
            Some(Version(2, 1, 325))
        );
        assert_eq!(parse_version("claude v2.1.9"), Some(Version(2, 1, 9)));
        assert_eq!(parse_version("2.1.325-beta.1"), Some(Version(2, 1, 325)));
        assert_eq!(parse_version("2.1"), None);
        assert_eq!(parse_version("no version here"), None);
        assert_eq!(parse_version(""), None);
    }

    #[test]
    fn versions_compare_numerically_not_as_text() {
        assert!(Version(2, 1, 1000) > Version(2, 1, 319));
        assert!(Version(2, 10, 0) > Version(2, 9, 999));
    }

    #[test]
    fn only_a_version_below_the_floor_turns_the_wake_hook_off() {
        assert_eq!(
            wake_support(Some("2.1.223 (Claude Code)")),
            Support::Unsupported(Version(2, 1, 223))
        );
        assert!(!wake_support(Some("2.1.223")).wake_enabled());
        assert!(wake_support(Some("2.1.224")).wake_enabled());
        assert!(wake_support(Some("3.0.0")).wake_enabled());
    }

    #[test]
    fn the_retired_watcher_needs_the_asyncrewake_floor() {
        let why = wake_support(Some("2.1.318")).retired_watcher_refusal();
        assert!(why.unwrap().contains("2.1.319"));
        assert!(
            wake_support(Some("2.1.319"))
                .retired_watcher_refusal()
                .is_none()
        );
        assert!(
            wake_support(Some("2.0.1"))
                .retired_watcher_refusal()
                .is_some()
        );
        assert!(wake_support(None).retired_watcher_refusal().is_none());
    }

    #[test]
    fn a_probe_that_cannot_tell_leaves_the_hook_on() {
        assert!(matches!(wake_support(None), Support::Unknown(_)));
        assert!(matches!(wake_support(Some("garbage")), Support::Unknown(_)));
        assert!(wake_support(None).wake_enabled());
        assert!(wake_support(Some("garbage")).wake_enabled());
    }

    #[test]
    fn a_probe_with_no_answer_says_why_and_leaves_the_hook_on() {
        for (probe, words) in [
            (ClaudeProbe::Missing, "not on the PATH"),
            (ClaudeProbe::Silent, "did not answer within 5 seconds"),
            (
                ClaudeProbe::Broken("Resource temporarily unavailable".into()),
                "Resource temporarily unavailable",
            ),
        ] {
            let support = wake_support_of(&probe);
            assert!(matches!(support, Support::Unknown(_)), "{probe:?}");
            assert!(support.wake_enabled());
            assert!(support.say().contains(words), "{}", support.say());
        }
        assert_eq!(
            wake_support_of(&ClaudeProbe::Answered("2.1.325 (Claude Code)".into())),
            Support::Supported(Version(2, 1, 325))
        );
        assert!(matches!(
            wake_support_of(&ClaudeProbe::Answered("no version".into())),
            Support::Unknown(_)
        ));
    }

    /// Owner decision 2026-12-05: no answer is tried once more, then refused.
    #[test]
    fn a_probe_that_is_silent_once_and_then_answers_succeeds() {
        let calls = std::cell::Cell::new(0);
        let got = probe_with(|| {
            calls.set(calls.get() + 1);
            if calls.get() == 1 {
                ClaudeProbe::Silent
            } else {
                ClaudeProbe::Answered("2.1.325 (Claude Code)".into())
            }
        });
        assert_eq!(got, ClaudeProbe::Answered("2.1.325 (Claude Code)".into()));
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn a_probe_that_fails_twice_is_refused_with_the_reason_after_one_retry() {
        for first in [ClaudeProbe::Silent, ClaudeProbe::Broken("first".into())] {
            let calls = std::cell::Cell::new(0);
            let got = probe_with(|| {
                calls.set(calls.get() + 1);
                if calls.get() == 1 {
                    first.clone()
                } else {
                    ClaudeProbe::Broken("second".into())
                }
            });
            assert_eq!(got, ClaudeProbe::Broken("second".into()));
            assert_eq!(calls.get(), 2, "exactly one retry");
        }
        let calls = std::cell::Cell::new(0);
        let got = probe_with(|| {
            calls.set(calls.get() + 1);
            ClaudeProbe::Silent
        });
        assert_eq!(got, ClaudeProbe::Silent);
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn a_claude_that_is_not_on_the_path_is_not_retried() {
        let calls = std::cell::Cell::new(0);
        let got = probe_with(|| {
            calls.set(calls.get() + 1);
            ClaudeProbe::Missing
        });
        assert_eq!(got, ClaudeProbe::Missing);
        assert_eq!(calls.get(), 1, "retrying cannot put claude on the PATH");
        assert!(wake_support_of(&got).say().contains("not on the PATH"));
    }

    #[test]
    fn an_answer_is_not_retried() {
        let calls = std::cell::Cell::new(0);
        probe_with(|| {
            calls.set(calls.get() + 1);
            ClaudeProbe::Answered("2.1.325".into())
        });
        assert_eq!(calls.get(), 1);
    }

    /// The total bound is stated: two limits and the pause (11 seconds of production limit and pause at most).
    #[test]
    fn the_total_probe_time_is_two_limits_and_one_pause() {
        assert_eq!(probe_bound(), PATIENCE * 2 + RETRY_PAUSE);
        assert!(probe_bound() <= Duration::from_millis(10_050));
    }

    /// #1866, #1878: the probe's limit is the production five seconds unless the test seam names another, and the seam
    /// needs both variables.
    #[test]
    fn the_probe_limit_is_five_seconds_unless_the_test_seam_names_one() {
        use std::ffi::OsString;
        let v = |t: &str| Some(OsString::from(t));
        assert_eq!(patience_from(None, None), PATIENCE);
        assert_eq!(patience_from(v("100"), None), PATIENCE, "no seams, no seam");
        assert_eq!(patience_from(None, v("1")), PATIENCE);
        assert_eq!(patience_from(v("100"), v("1")), Duration::from_millis(100));
        for bad in ["0", "-3", "soon", ""] {
            assert_eq!(patience_from(v(bad), v("1")), PATIENCE, "{bad:?}");
        }
    }

    #[test]
    fn a_limit_is_said_in_seconds_or_milliseconds() {
        assert_eq!(said(Duration::from_secs(5)), "5 seconds");
        assert_eq!(said(Duration::from_millis(150)), "150 ms");
        assert_eq!(said(Duration::from_millis(1500)), "1500 ms");
    }

    /// #2385: the child that ran out of time is gone, reaped included (the process table still lists a zombie). The
    /// `claude` is a script found on the PATH of its own that the command is given.
    #[cfg(unix)]
    #[test]
    fn a_try_that_runs_out_of_time_kills_and_reaps_its_child() {
        use crate::harness::{Lookup, ProcessTable, PsTable};
        use std::os::unix::fs::PermissionsExt;
        let dir = TestDir::new("probe");
        let program = dir.join("claude");
        std::fs::write(&program, "#!/bin/sh\necho $$ > \"$0.pid\"\nexec sleep 60\n").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut claude = Command::new("claude");
        claude.env("PATH", format!("{}:/usr/bin:/bin", dir.display()));
        assert_eq!(
            version_of(&mut claude, Duration::from_secs(5)),
            ClaudeProbe::Silent
        );
        let pid = std::fs::read_to_string(dir.join("claude.pid")).unwrap();
        assert_eq!(PsTable.lookup(pid.trim().parse().unwrap()), Lookup::Missing);
    }

    #[test]
    fn a_measured_version_is_kept_and_no_answer_is_not() {
        let calls = std::cell::Cell::new(0);
        let ask = |kept: &Kept, keep, probe: ClaudeProbe| {
            kept.support(keep, || {
                calls.set(calls.get() + 1);
                probe
            })
        };
        let long = Duration::from_secs(3600);
        let answer = || ClaudeProbe::Answered("2.1.325".into());
        let kept = Kept::new();
        for _ in 0..2 {
            assert!(matches!(
                ask(&kept, long, ClaudeProbe::Silent),
                Support::Unknown(_)
            ));
        }
        assert_eq!(calls.get(), 2, "no answer is asked for again");
        let measured = Support::Supported(Version(2, 1, 325));
        assert_eq!(ask(&kept, long, answer()), measured);
        assert_eq!(ask(&kept, long, ClaudeProbe::Missing), measured);
        assert_eq!(calls.get(), 3, "the kept version is not probed again");
        assert!(matches!(
            ask(&kept, Duration::ZERO, ClaudeProbe::Missing),
            Support::Unknown(_)
        ));
        assert_eq!(calls.get(), 4, "an old reading is measured again");
    }

    #[test]
    fn the_sentence_names_the_version_the_floor_and_what_still_works() {
        let s = wake_support(Some("2.0.1")).say();
        assert!(s.contains("2.0.1") && s.contains("2.1.224") && s.contains("off"));
        assert!(s.contains("next prompt"));
        assert!(!s.contains('\u{2014}'));
    }
}

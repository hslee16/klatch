//! What the coding agent on this machine supports, found by asking it (#482, DESIGN D9 "a version probe gates the
//! feature"). The one feature that depends on the harness version today is the wake watcher: it relies on a hook
//! flag, `asyncRewake`, which a Claude Code too old to have it ignores. A probe that says the harness is too old
//! turns the watcher off and `klatch doctor` says why; a probe that cannot tell (no `claude` on the path, an answer
//! that is not a version) turns nothing off, since "unknown" is never "unsupported" (the rule of the liveness probe).
//! Nothing is written and no environment is read.

use std::process::{Command, Stdio};
use std::time::Duration;

/// A harness version, compared field by field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub u64, pub u64, pub u64);

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

/// The oldest Claude Code on which `asyncRewake` was seen to wake an idle session (RESEARCH-NOTES 47.3 ran 2.1.319
/// to 2.1.325). An older one may work too; nothing there was measured, so the watcher is not trusted on it.
pub const ASYNC_REWAKE_FLOOR: Version = Version(2, 1, 319);

/// How long `claude --version` may take.
const PATIENCE: Duration = Duration::from_secs(5);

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

/// Whether the wake watcher can be relied on, and why not.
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
    /// Whether the wake watcher may run: only a probe that answered "too old" turns it off.
    pub fn wake_enabled(&self) -> bool {
        !matches!(self, Support::Unsupported(_))
    }

    /// One sentence for doctor and for the watcher's own refusal.
    pub fn say(&self) -> String {
        match self {
            Support::Supported(v) => format!(
                "claude {v} supports asyncRewake (the oldest measured is {ASYNC_REWAKE_FLOOR}), so the wake hook is on"
            ),
            Support::Unsupported(v) => format!(
                "claude {v} is older than {ASYNC_REWAKE_FLOOR}, the oldest on which asyncRewake was measured, so the wake hook is off (hooks still deliver messages at the next prompt)"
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
            Some(v) if v >= ASYNC_REWAKE_FLOOR => Support::Supported(v),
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
                "claude --version did not answer within {} seconds",
                PATIENCE.as_secs()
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
    crate::sync::within(PATIENCE, || version_of("claude".as_ref())).unwrap_or(ClaudeProbe::Silent)
}

/// How long `version_of` keeps trying while the program is busy (ETXTBSY), and the pause between tries. Shorter than
/// `PATIENCE`, so a program that stays busy gives up before the probe's own limit does.
const BUSY_LIMIT: Duration = Duration::from_secs(3);
const BUSY_PAUSE: Duration = Duration::from_millis(10);

/// Run `program --version` and say what came of it. A program that is "busy" (ETXTBSY, `ExecutableFileBusy`: some
/// process holds the file open for writing, as a sibling's fork does for an instant after a script is written, or an
/// updater does while it replaces `claude`; Linux does this, macOS does not) is tried again for up to `BUSY_LIMIT`:
/// that state passes on its own, and giving up on it read a harness that was there as unknown. Any other failure to run
/// is reported at once, with its reason.
fn version_of(program: &std::ffi::OsStr) -> ClaudeProbe {
    let started = std::time::Instant::now();
    loop {
        let run = Command::new(program)
            .arg("--version")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output();
        return match run {
            Err(e)
                if e.kind() == std::io::ErrorKind::ExecutableFileBusy
                    && started.elapsed() < BUSY_LIMIT =>
            {
                std::thread::sleep(BUSY_PAUSE);
                continue;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => ClaudeProbe::Missing,
            Err(e) => ClaudeProbe::Broken(e.to_string()),
            Ok(o) if o.status.success() => {
                ClaudeProbe::Answered(String::from_utf8_lossy(&o.stdout).into_owned())
            }
            Ok(o) => ClaudeProbe::Broken(format!("it exited with {}", o.status)),
        };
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

#[cfg(test)]
mod tests {
    use super::*;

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
            wake_support(Some("2.1.318 (Claude Code)")),
            Support::Unsupported(Version(2, 1, 318))
        );
        assert!(!wake_support(Some("2.1.318")).wake_enabled());
        assert!(wake_support(Some("2.1.319")).wake_enabled());
        assert!(wake_support(Some("3.0.0")).wake_enabled());
    }

    #[test]
    fn a_probe_that_cannot_tell_leaves_the_hook_on() {
        assert!(matches!(wake_support(None), Support::Unknown(_)));
        assert!(matches!(wake_support(Some("garbage")), Support::Unknown(_)));
        assert!(wake_support(None).wake_enabled());
        assert!(wake_support(Some("garbage")).wake_enabled());
    }

    /// A script `claude` in a directory of its own with this body, executable.
    fn script(tag: &str, body: &str) -> (crate::store::test_dir::TestDir, std::path::PathBuf) {
        use std::os::unix::fs::PermissionsExt;
        let dir = crate::store::test_dir::TestDir::new(tag);
        let path = dir.join("claude");
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        (dir, path)
    }

    const PRINTS_A_VERSION: &str = "printf '%s\\n' '2.1.325 (Claude Code)'";

    #[test]
    fn each_way_of_not_getting_an_answer_is_told_apart() {
        let (dir, path) = script("flaky-fixes-probe-kinds", PRINTS_A_VERSION);
        assert_eq!(
            version_of(path.as_os_str()),
            ClaudeProbe::Answered("2.1.325 (Claude Code)\n".into())
        );
        assert_eq!(
            version_of(dir.join("nope").as_os_str()),
            ClaudeProbe::Missing
        );
        let (_d, failing) = script("flaky-fixes-probe-exit", "exit 3");
        let ClaudeProbe::Broken(why) = version_of(failing.as_os_str()) else {
            panic!("a failing exit is Broken")
        };
        assert!(why.contains("exited"), "{why}");
        // a file that is there but cannot be executed is not "missing"
        let plain = dir.join("plain");
        std::fs::write(&plain, "x").unwrap();
        assert!(matches!(
            version_of(plain.as_os_str()),
            ClaudeProbe::Broken(_)
        ));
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

    /// The script, held open for writing by the returned handle: while that handle lives, executing the script fails
    /// with ETXTBSY ("Text file busy") on Linux, the state a sibling thread's fork leaves for a moment (#570), or an
    /// updater that is rewriting `claude` leaves for longer. macOS does not refuse, so these two run on Linux only.
    #[cfg(target_os = "linux")]
    fn busy_script(
        tag: &str,
    ) -> (
        crate::store::test_dir::TestDir,
        std::path::PathBuf,
        std::fs::File,
    ) {
        let (dir, path) = script(tag, PRINTS_A_VERSION);
        let held = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        (dir, path, held)
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_claude_that_is_busy_for_a_moment_still_answers() {
        let (_dir, path, held) = busy_script("flaky-fixes-busy-moment");
        let plain = Command::new(&path).arg("--version").output();
        assert_eq!(
            plain.err().map(|e| e.kind()),
            Some(std::io::ErrorKind::ExecutableFileBusy),
            "precondition: a file open for writing is refused as busy"
        );
        let release = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            drop(held);
        });
        let answer = version_of(path.as_os_str());
        release.join().unwrap();
        assert_eq!(
            answer,
            ClaudeProbe::Answered("2.1.325 (Claude Code)\n".into())
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_claude_that_stays_busy_gives_up_inside_the_probe_limit() {
        let (_dir, path, _held) = busy_script("flaky-fixes-busy-for-good");
        let started = std::time::Instant::now();
        assert!(matches!(
            version_of(path.as_os_str()),
            ClaudeProbe::Broken(_)
        ));
        assert!(started.elapsed() < PATIENCE, "{:?}", started.elapsed());
    }

    #[test]
    fn the_sentence_names_the_version_the_floor_and_what_still_works() {
        let s = wake_support(Some("2.0.1")).say();
        assert!(s.contains("2.0.1") && s.contains("2.1.319") && s.contains("off"));
        assert!(s.contains("next prompt"));
        assert!(!s.contains('\u{2014}'));
    }
}

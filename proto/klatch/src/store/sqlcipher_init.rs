//! SQLCipher's one-time start-up, done once and to the end before any thread opens a database (#1933).
//!
//! SQLite's `sqlite3_initialize` marks itself done (`isInit = 1`) and only then runs SQLCipher's own start-up
//! (`sqlcipher_extra_init`, which sets up its mutexes, its private heap and its crypto provider). A second thread that
//! calls `sqlite3_initialize` in that gap sees `isInit` and returns at once, and its first `PRAGMA key` then fails with
//! "sqlcipher not initialized" and "PRAGMA key requires a key of one or more characters". The first use of SQLCipher in a
//! process from several threads at once (the server opening a store for two members that join together) can hit it.
//!
//! The fix is to have one thread run the start-up while the rest wait for it: every place that opens a database first
//! calls `sqlcipher_ready`, a `Once`, so the thread that arrives first opens one throwaway in-memory connection, which
//! runs `sqlite3_initialize` to the end, and the others block until it has. The test below fails if a place that opens a
//! database skips it.

use std::sync::Once;
use std::time::{Duration, Instant};

static READY: Once = Once::new();

/// Make sure SQLite and SQLCipher are fully initialised in this process. Cheap after the first call. Call it before
/// every `Connection::open*` (a guard test checks that).
pub(crate) fn sqlcipher_ready() {
    READY.call_once(|| {
        // a start-up that never finishes shows as an error from the open that follows, so the answer is not needed
        let _ = run_ready(open_throwaway, key_probe, READY_PATIENCE);
    });
}

/// How long the first caller waits for SQLCipher's start-up before it gives up and lets the real open report the error.
const READY_PATIENCE: Duration = Duration::from_secs(10);

/// Open one throwaway in-memory connection. rusqlite calls `sqlite3_initialize` (through its threading-mode check) on
/// this thread, with no unsafe code here. Its result is not needed: a failed start-up shows as an error from the open
/// that follows.
fn open_throwaway() {
    let _ = rusqlite::Connection::open_in_memory();
}

/// Whether SQLCipher's start-up has finished: a keyed connection only works after `sqlcipher_extra_init` has set its
/// ready flag, and SQLCipher offers no other signal for it.
fn key_probe() -> bool {
    rusqlite::Connection::open_in_memory()
        .and_then(|c| c.execute_batch("PRAGMA key = 'probe'"))
        .is_ok()
}

/// The body of `sqlcipher_ready`, with its two steps passed in so a test can force the interleaving: `open` runs
/// `sqlite3_initialize` on this thread, then `probe` is asked until it says SQLCipher is ready (or `patience` runs out;
/// returns whether it was ready). The probe is needed because `open` returns at once when some other thread is already
/// part-way through `sqlite3_initialize` (a thread that opens a database without calling `sqlcipher_ready`, as the tests
/// that use `Connection::open` directly do): SQLite's early-out is taken as soon as `isInit` is set, before SQLCipher's
/// start-up has finished, so without the probe the `Once` would complete too soon and let the callers it gates in early.
fn run_ready(open: impl FnOnce(), mut probe: impl FnMut() -> bool, patience: Duration) -> bool {
    open();
    let deadline = Instant::now() + patience;
    while !probe() {
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::yield_now();
    }
    true
}

#[cfg(test)]
mod tests {
    use super::run_ready;
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    /// `open` returning while another thread is still inside SQLCipher's start-up (the early-out) must not end the wait:
    /// the probe says "not ready" twice, and `run_ready` has to keep asking until it says ready (#1505, #1933).
    #[test]
    fn ready_waits_for_the_start_up_another_thread_is_still_running() {
        let mut asked = 0;
        let ready = run_ready(
            || {},
            || {
                asked += 1;
                asked > 2
            },
            Duration::from_secs(30),
        );
        assert!(ready);
        assert_eq!(asked, 3, "it stopped asking before the start-up finished");
    }

    #[test]
    fn ready_gives_up_after_its_patience_and_says_so() {
        assert!(!run_ready(|| {}, || false, Duration::from_millis(20)));
    }

    /// The real start-up, whichever thread ran it, leaves the probe passing.
    #[test]
    fn after_sqlcipher_ready_the_probe_passes() {
        super::sqlcipher_ready();
        assert!(super::key_probe());
    }

    /// A file that is a `#[cfg(test)]` module as a whole: `tests.rs` or `*_tests.rs`.
    fn is_test_file(path: &Path) -> bool {
        let stem = path.file_stem().unwrap().to_string_lossy();
        stem == "tests" || stem.ends_with("_tests")
    }

    /// Whether `after` begins a module named `tests` or `*_tests`.
    fn is_tests_module(after: &str) -> bool {
        let Some(rest) = after
            .strip_prefix("pub(crate) mod ")
            .or_else(|| after.strip_prefix("mod "))
        else {
            return false;
        };
        let name: String = rest
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        name == "tests" || name.ends_with("_tests")
    }

    /// The production part of every Rust file under `dir`: its path and the text up to its test module.
    fn production_sources(dir: &Path, out: &mut Vec<(PathBuf, String)>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                if name != "tests" && name != "golden" {
                    production_sources(&path, out);
                }
            } else if path.extension().is_some_and(|e| e == "rs") && !is_test_file(&path) {
                let text = std::fs::read_to_string(&path).unwrap();
                // the first `#[cfg(test)]` that opens a module of tests (a `cfg(test)` on an item or statement does not end the
                // code, nor does one on a helper module)
                let end = text
                    .match_indices("#[cfg(test)]\n")
                    .map(|(at, tag)| (at, text[at + tag.len()..].trim_start()))
                    .find(|(_, after)| is_tests_module(after))
                    .map_or(text.len(), |(at, _)| at);
                out.push((path, text[..end].to_string()));
            }
        }
    }

    #[test]
    fn every_place_that_opens_a_database_waits_for_sqlcipher_to_be_ready() {
        let mut files = Vec::new();
        production_sources(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut files,
        );
        let mut opens = 0;
        let mut missing = Vec::new();
        for (path, text) in &files {
            if path.ends_with("store/sqlcipher_init.rs") {
                continue;
            }
            let lines: Vec<&str> = text.lines().collect();
            for (i, line) in lines.iter().enumerate() {
                let code = line.split("//").next().unwrap();
                if !code.contains("Connection::open") {
                    continue;
                }
                opens += 1;
                let from = i.saturating_sub(8);
                if !lines[from..=i]
                    .iter()
                    .any(|l| l.contains("sqlcipher_ready()"))
                {
                    missing.push(format!("{}:{}", path.display(), i + 1));
                }
            }
        }
        assert!(
            opens >= 10,
            "the scan found only {opens} opens, so it is looking in the wrong place"
        );
        assert!(
            missing.is_empty(),
            "these open a database without calling sqlcipher_ready() first (#1933): {missing:#?}"
        );
    }
}

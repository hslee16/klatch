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

static READY: Once = Once::new();

/// Make sure SQLite and SQLCipher are fully initialised in this process. Cheap after the first call. Call it before
/// every `Connection::open*` (a guard test checks that).
pub(crate) fn sqlcipher_ready() {
    READY.call_once(|| {
        // Opening a connection makes rusqlite call `sqlite3_initialize` (through its threading-mode check) on this
        // thread, which runs SQLCipher's start-up to the end before the open returns, with no unsafe code here. Its
        // result is not needed: a failed start-up shows as an error from the open that follows.
        let _ = rusqlite::Connection::open_in_memory();
    });
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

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

//! The allowlist of raw echoes that are safe, and the files the guard reads.

use std::path::{Path, PathBuf};

use super::rules::Echo;

/// The sites where a raw echo is safe, one per line: `file<TAB>function<TAB>format string (Debug form)<TAB>argument<TAB>reason`.
/// The file is relative to `src`. An entry holds only a value that is validated before the error is built (and says
/// by what), a number, or text that is not a caller's; nothing that was fixed is listed, and an entry that matches no
/// echo fails the test, so the list cannot rot.
const ALLOWED_TSV: &str = include_str!("../echo_guard_allowed.tsv");

pub(super) type Entry = [&'static str; 5];

pub(super) fn allowed_entries() -> Vec<Entry> {
    ALLOWED_TSV
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            assert_eq!(
                f.len(),
                5,
                "a line of echo_guard_allowed.tsv needs five tab-separated fields: {l}"
            );
            [f[0], f[1], f[2], f[3], f[4]]
        })
        .collect()
}

/// The path of a file relative to `src`.
pub(super) fn rel(file: &str) -> &str {
    file.split("/src/").nth(1).unwrap_or(file)
}

pub(super) fn matches_entry(e: &Echo, a: &[&str; 5]) -> bool {
    rel(&e.file) == a[0] && e.func == a[1] && format!("{:?}", e.template) == a[2] && e.arg == a[3]
}

pub(super) fn allowed(e: &Echo) -> bool {
    allowed_entries().iter().any(|a| matches_entry(e, a))
}

/// The directories the guard reads (relative to `src`).
pub(super) const SCANNED: &[&str] = &["gateway", "session", "keys", "init", "commands"];

/// Single files read as well: the error text of the domain and the store sites that echo a caller.
const SCANNED_FILES: &[&str] = &[
    "domain/error.rs",
    "domain/labels.rs",
    "store/sqlite/releases.rs",
    "store/sqlite/api/policy.rs",
    "store/sqlite/credentials.rs",
];

/// The directories under a scanned one that hold no production source.
const SKIPPED_DIRS: &[&str] = &["tests", "test_support", "conformance", "memory_spike"];

fn is_test_file(p: &Path) -> bool {
    let stem = p.file_stem().unwrap().to_string_lossy();
    stem.ends_with("_tests") || stem == "tests"
}

fn is_source_file(p: &Path) -> bool {
    !p.is_dir() && p.extension().is_some_and(|x| x == "rs") && !is_test_file(p)
}

fn source_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        if p.is_dir() && !SKIPPED_DIRS.contains(&name.as_str()) {
            source_files(&p, out);
        } else if is_source_file(&p) {
            out.push(p);
        }
    }
}

/// The files the guard reads, each with the directory it was found under (`files` for a single file).
pub(super) fn scanned_files() -> Vec<(String, PathBuf)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut all = Vec::new();
    for d in SCANNED {
        let mut files = Vec::new();
        source_files(&root.join(d), &mut files);
        assert!(!files.is_empty(), "no source files under {d}");
        all.extend(files.into_iter().map(|f| (d.to_string(), f)));
    }
    for f in SCANNED_FILES {
        all.push(("files".to_string(), root.join(f)));
    }
    all
}

/// Each scanned file as (directory it was found under, path with `/` separators, source).
pub(super) fn scanned_sources() -> Vec<(String, String, String)> {
    scanned_files()
        .into_iter()
        .map(|(dir, f)| {
            let src = std::fs::read_to_string(&f).unwrap();
            (dir, f.to_string_lossy().replace('\\', "/"), src)
        })
        .collect()
}

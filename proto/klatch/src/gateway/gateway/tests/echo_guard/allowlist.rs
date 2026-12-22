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
    rel_in(&env!("CARGO_MANIFEST_DIR").replace('\\', "/"), file)
}

/// `rel` for a crate at `root`: only the exact `root/src/` prefix is taken off, so a checkout whose own path holds a `src`
/// directory (mounted at `/src`, as `proto/linux-discovery/run.sh` does) is not cut at that one (#1946). A name that is not
/// under `root` (a planted source in a test) keeps the old reading: what follows its first `/src/`.
pub(super) fn rel_in<'a>(root: &str, file: &'a str) -> &'a str {
    let prefix = format!("{}/src/", root.trim_end_matches('/'));
    match file.strip_prefix(prefix.as_str()) {
        Some(under_src) => under_src,
        None => file.split("/src/").nth(1).unwrap_or(file),
    }
}

pub(super) fn matches_entry(e: &Echo, a: &[&str; 5]) -> bool {
    rel(&e.file) == a[0] && e.func == a[1] && format!("{:?}", e.template) == a[2] && e.arg == a[3]
}

pub(super) fn allowed(e: &Echo) -> bool {
    allowed_entries().iter().any(|a| matches_entry(e, a))
}

/// The directories the guard reads (relative to `src`).
pub(super) const SCANNED: &[&str] = &[
    "gateway",
    "session",
    "keys",
    "init",
    "commands",
    "admin",
    "proof",
    "jev",
    "harness",
    "member",
    "args",
    "client",
    "codex",
    "doctor",
    "protocol",
    "domain",
    "store",
    "gateway_cli",
    "hooks",
];

/// Single files at the top of `src` that are read: the command modules and the small ones.
const SCANNED_FILES: &[&str] = &[
    "clap_safe.rs",
    "client.rs",
    "codex.rs",
    "ensure_receivers.rs",
    "exit_code.rs",
    "init_codex.rs",
    "init_pi_omp.rs",
    "lib.rs",
    "sync.rs",
    "mediator.rs",
    "router.rs",
    "jev.rs",
    "consent.rs",
    "main.rs",
    "run.rs",
    "worker.rs",
    "anchor.rs",
    "bounded_read.rs",
    "roles.rs",
    "judge.rs",
    "gateway_cli.rs",
];

/// The entries directly under `src` the guard does not read yet: none, every directory and file is read or holds no
/// production source (#1865). A new directory or file at the top of `src` fails the guard until it is scanned or listed.
const NOT_YET_SCANNED: &[&str] = &[];

/// The entries directly under `src` that hold no production source.
const NOT_PRODUCTION: &[&str] = &[
    "kani_proofs",
    "mediator",
    "roles",
    "shuttle_tests",
    "shuttle_tests.rs",
];

/// The entries directly under `src` that are neither scanned nor listed as not scanned yet, and the listed ones that
/// are gone or scanned (each list must stay exact).
pub(super) fn unlisted_and_stale_top_entries() -> (Vec<String>, Vec<&'static str>) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let names: Vec<String> = std::fs::read_dir(&root)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    let listed = |n: &str| {
        NOT_YET_SCANNED.contains(&n) || NOT_PRODUCTION.contains(&n) || SCANNED_FILES.contains(&n)
    };
    let unlisted = names
        .iter()
        .filter(|n| !SCANNED.contains(&n.as_str()) && !listed(n))
        .cloned()
        .collect();
    let stale = NOT_YET_SCANNED
        .iter()
        .chain(NOT_PRODUCTION)
        .filter(|n| {
            !names.iter().any(|x| x == *n) || SCANNED.contains(n) || SCANNED_FILES.contains(n)
        })
        .copied()
        .collect();
    (unlisted, stale)
}

/// The directories under a scanned one that hold no production source.
const SKIPPED_DIRS: &[&str] = &["tests", "test_support", "conformance", "minimal_store"];

pub(super) fn is_test_file(p: &Path) -> bool {
    let stem = p.file_stem().unwrap().to_string_lossy();
    stem.ends_with("_tests") || stem == "tests"
}

fn is_source_file(p: &Path) -> bool {
    !p.is_dir()
        && p.extension().is_some_and(|x| x == "rs")
        && !is_test_file(p)
        && !is_cfg_test_module(p)
}

/// Whether `file` is a module its directory's `mod.rs` declares under `#[cfg(test)]`: test code whatever its name (#1865).
fn is_cfg_test_module(file: &Path) -> bool {
    let (Some(dir), Some(stem)) = (
        file.parent(),
        file.file_stem().map(|s| s.to_string_lossy().to_string()),
    ) else {
        return false;
    };
    // the file that declares the modules of a directory: its `mod.rs`, or the file named like it beside it (`pii.rs`)
    let beside = dir
        .file_name()
        .map(|n| dir.with_file_name(format!("{}.rs", n.to_string_lossy())));
    [Some(dir.join("mod.rs")), beside]
        .into_iter()
        .flatten()
        .filter_map(|p| std::fs::read_to_string(p).ok())
        .any(|parent| declares_under_cfg_test(&parent, &stem))
}

/// Whether `source` declares `mod stem;` (with any visibility) under a `#[cfg(test)]` attribute.
fn declares_under_cfg_test(source: &str, stem: &str) -> bool {
    let lines: Vec<&str> = source.lines().map(str::trim).collect();
    lines.iter().enumerate().any(|(n, line)| {
        let rest = match line.strip_prefix("pub") {
            Some(r) if r.starts_with('(') => r.split_once(')').map_or("", |(_, t)| t.trim_start()),
            Some(r) => r.trim_start(),
            None => line,
        };
        rest == format!("mod {stem};")
            && lines[..n]
                .iter()
                .rev()
                .take_while(|l| l.starts_with("#["))
                .any(|l| *l == "#[cfg(test)]")
    })
}

pub(super) fn source_files(dir: &Path, out: &mut Vec<PathBuf>) {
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

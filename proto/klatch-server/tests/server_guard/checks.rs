//! The assertions and lookups the tests of `no_network.rs` share: a file of the sources, an order of checks in a body,
//! the bind count, the planted sources each scan must flag, the dependents of a crate. Not a test file.

use super::allowed::{NetAllowance, net_allowance_for};
use super::corpus::{DAEMON_NAME_LINES, NEVER_LINES};
use super::{
    DAEMON_ONLY, TCP_LISTENERS, file_problems, line_problems, tls_problems, token_problems,
};
use crate::scan_common::{FEATURES, code_of, net_scan, tree};
use std::path::Path;

/// The file `rel` of `sources`, or a panic naming it.
pub fn source<'a>(sources: &'a [(String, String)], rel: &str) -> &'a str {
    sources
        .iter()
        .find(|(r, _)| r == rel)
        .map(|(_, text)| text.as_str())
        .unwrap_or_else(|| panic!("{rel}"))
}

/// Each of `steps` is in `body`, in that order: a check comes before what it guards.
pub fn assert_in_order(body: &str, steps: &[&str], why: &str) {
    let at: Vec<usize> = steps
        .iter()
        .map(|s| {
            body.find(s)
                .unwrap_or_else(|| panic!("{s} is missing ({why})"))
        })
        .collect();
    assert!(
        at.windows(2).all(|w| w[0] < w[1]),
        "{why}: {steps:?} at {at:?}"
    );
}

/// How many binds the tokens of `src` hold, through `TcpListener`, `Listener` and any alias of them.
pub fn bind_count(src: &str) -> usize {
    net_scan::assoc_calls_aliased(src, TCP_LISTENERS, "bind").len()
}

/// Each source in `cases` gives exactly its bind count.
pub fn assert_bind_counts(cases: &[(&str, usize)]) {
    for (src, want) in cases {
        assert_eq!(bind_count(src), *want, "{src}");
    }
}

/// The token scans flag every one of `cases` (what, file, source).
pub fn assert_token_flagged(cases: &[(&str, &str, &str)]) {
    for (what, rel, src) in cases {
        assert!(!token_problems(rel, src).is_empty(), "not flagged: {what}");
    }
}

/// The token scans flag every one of `cases` (what, source) in a new file under `src/`.
pub fn assert_token_flagged_in(rel: &str, cases: &[(&str, &str)]) {
    for (what, src) in cases {
        assert!(!token_problems(rel, src).is_empty(), "not flagged: {what}");
    }
}

/// The names of `deps` that are in `forbidden`.
pub fn present<'a>(deps: &[String], forbidden: &[&'a str]) -> Vec<&'a str> {
    forbidden
        .iter()
        .copied()
        .filter(|n| deps.iter().any(|d| d == n))
        .collect()
}

/// The files other than the loopback module whose code names `name`.
pub fn callers<'a>(sources: &'a [(String, String)], name: &str) -> Vec<&'a str> {
    sources
        .iter()
        .filter(|(rel, t)| {
            rel != "src/loopback.rs" && t.lines().map(code_of).any(|l| l.contains(name))
        })
        .map(|(rel, _)| rel.as_str())
        .collect()
}

/// The crates of klatch-server's build that depend on `krate` directly, sorted and without repeats.
pub fn server_dependents(krate: &str) -> Vec<String> {
    let mut args = vec![
        "-p",
        "klatch-server",
        "--edges",
        "normal,build",
        "--invert",
        krate,
        "--depth",
        "1",
    ];
    args.extend(FEATURES);
    let mut names: Vec<String> = tree(&args).into_iter().skip(1).collect();
    names.sort();
    names.dedup();
    names
}

/// An allowance matches its own line in its own file, whatever the indentation, and nothing else: no other file, and no
/// line that adds to it.
pub fn assert_allowance_is_exact(a: &NetAllowance) {
    assert!(
        net_allowance_for(a.file, &format!("   {}  ", a.line)).is_some(),
        "{}",
        a.line
    );
    for other in [
        "src/other.rs",
        "tests/other.rs",
        "src/daemon_peers.rs",
        "x/src/daemon_peer.rs",
    ] {
        assert!(
            net_allowance_for(other, a.line).is_none(),
            "{other}: {}",
            a.line
        );
    }
    assert!(net_allowance_for(a.file, &format!("{} libc::connect(1, 2, 3);", a.line)).is_none());
    assert!(net_allowance_for(a.file, &format!("{}x", a.line)).is_none());
}

/// Calls of the socket family that are on no allowed line.
pub const UNLISTED_CALLS: &[&str] = &[
    "fn f() { unsafe { libc::connect(1, 2, 3) }; }",
    "fn f() { unsafe { libc::socket(libc::AF_INET, libc::SOCK_STREAM, 0) }; }",
    "fn f() { unsafe { libc::bind(1, 2, 3) }; }",
    "fn f() { unsafe { libc::listen(1, 2) }; }",
    "fn f() { unsafe { libc::syscall(41) }; }",
];

/// A throwaway crate directory under cargo's temporary directory, with these files.
pub fn temp_crate(tag: &str, files: &[(&str, &str)]) -> std::path::PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("server-guard-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for (rel, text) in files {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    root
}

/// Each `(name, line)` of `cases` is flagged as `uses {name}{suffix}` by the line scans in every file of `flagged`, and in
/// no file of `allowed`.
fn assert_line_flagged(cases: &[(&str, &str)], suffix: &str, flagged: &[&str], allowed: &[&str]) {
    for (name, line) in cases {
        let want = format!("at: uses {name}{suffix}");
        let has = |rel: &str| line_problems(rel, line, "at").contains(&want);
        for rel in flagged {
            assert!(has(rel), "not flagged in {rel}: {line}");
        }
        for rel in allowed {
            assert!(!has(rel), "flagged in {rel}: {line}");
        }
    }
}

/// The planted cases of #1840, each of which a mutant of the guard once passed: every name never allowed, in every kind
/// of file; every daemon-only name outside the daemon module and not in it; a skip name in shipped code and in a
/// `_tests.rs` file; a violation only the token scans see, through `file_problems`; the program a start is reported by;
/// and a check order given reversed.
pub fn assert_planted_judgments() {
    let everywhere = ["src/loopback.rs", "src/daemon.rs", "src/wire_http.rs"];
    assert_line_flagged(NEVER_LINES, "", &everywhere, &[]);
    let outside = ["src/loopback.rs", "src/wire_http.rs"];
    assert_line_flagged(
        DAEMON_NAME_LINES,
        " outside the daemon module",
        &outside,
        DAEMON_ONLY,
    );
    let usage = "let help = \"there is no with_no_client_auth option\";";
    assert!(!tls_problems("src/wire_https.rs", usage).is_empty());
    assert!(tls_problems("src/wire_https_tests.rs", usage).is_empty());
    let token_only = "fn f() { let s = TcpStream::connect(a); }";
    assert!(line_problems("src/loopback.rs", token_only, "at").is_empty());
    assert!(!file_problems("src/loopback.rs", token_only).is_empty());
    let curl = token_problems("src/x.rs", "fn f() { Command::new(\"curl\"); }");
    assert!(curl.iter().any(|p| p.ends_with(": runs curl")), "{curl:?}");
    let reversed =
        std::panic::catch_unwind(|| assert_in_order("b(); a();", &["a(", "b("], "planted"));
    assert!(reversed.is_err(), "a reversed order passed");
}

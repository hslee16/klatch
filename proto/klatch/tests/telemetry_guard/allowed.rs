//! The exact-line network allowances and the OS-level network scan of one source file.

use super::programs::TEST_ONLY_SPAWNERS;
use super::{
    CLIENT_CONNECTS, SESSION_INBOX, SOCKETS, TEST_ONLY_LOOPBACK_SERVERS, declared_under_cfg_test,
    manifest, may_connect_unix_socket, module_name, socket_allowed,
};
use crate::net_scan;

/// A use of an OS-level network call that is allowed, by exact file and exact line, with the reason. `test_only` needs
/// the file to be declared `#[cfg(test)] mod name;` by its parent, so it is never part of a shipped binary. Nothing
/// else is allowed: a new line needs a new entry here, and an entry that matches no line (or more than one) fails
/// `every_network_allowance_matches_exactly_one_real_line`.
pub struct NetAllowance {
    pub file: &'static str,
    pub line: &'static str,
    /// How many times the line occurs in the file.
    pub count: usize,
    pub test_only: bool,
    pub reason: &'static str,
}

pub const NET_ALLOWED: &[NetAllowance] = &[
    NetAllowance {
        file: "tests/harness_peer_identity.rs",
        line: "use std::os::unix::net::{UnixListener, UnixStream};",
        count: 1,
        test_only: true,
        reason: "an integration test (experiment 14.3, #29) of the peer-pid lookup: it listens on a Unix socket in its own \
                 temporary directory and connects to it from the same test, so the pid of a local process can be read; it \
                 is a test crate, never part of a shipped binary, and no network is involved",
    },
    NetAllowance {
        file: "tests/harness_peer_identity.rs",
        line: "let listener = UnixListener::bind(&socket).unwrap();",
        count: 2,
        test_only: true,
        reason: "the same test, in its two cases: a Unix listener bound in its own temporary directory (a path under the \
                 SUN_LEN limit it checks), so the pid of the local connecting process can be read; a test crate, no network",
    },
    NetAllowance {
        file: "tests/harness_peer_identity.rs",
        line: "fn peer_pid(stream: &UnixStream) -> Option<u32> {",
        count: 1,
        test_only: true,
        reason: "the same test: the helper that reads the pid at the other end of a local Unix socket with getsockopt; it \
                 takes a stream the test already holds and opens, binds and connects nothing",
    },
    NetAllowance {
        file: "tests/harness_peer_identity.rs",
        line: "fn getsockopt(",
        count: 1,
        test_only: true,
        reason: "the same test: getsockopt(LOCAL_PEERPID or SO_PEERCRED) on that local Unix socket, to learn the pid at the \
                 other end; it declares the one function it calls and nothing that opens, binds or connects a socket",
    },
    NetAllowance {
        file: "src/harness/hooks_pointer/tests.rs",
        line: "unsafe { libc::socketpair(libc::AF_UNIX, libc::SOCK_STREAM, 0, fds.as_mut_ptr()) },",
        count: 1,
        test_only: true,
        reason: "the #1770 fixture: an unnamed pair of connected Unix sockets inside the test process, used only to hand the \
             hooks-pointer reader a socket file handle so its type check can be tested; no name, no address, nothing \
             leaves the process",
    },
    NetAllowance {
        file: "tests/wake_inbox.rs",
        line: "use std::os::unix::net::UnixListener;",
        count: 1,
        test_only: true,
        reason: "an integration test of `klatch wake --inbox` (#3168): it stands in for a Claude Code session's inbox with a \
                 Unix listener in its own temporary directory and reads what the watcher writes there; a test crate, never \
                 part of a shipped binary, and no network is involved",
    },
    NetAllowance {
        file: "tests/wake_inbox.rs",
        line: "let listener = UnixListener::bind(&path).unwrap();",
        count: 1,
        test_only: true,
        reason: "the same test: the fake session inbox, bound at a path under its own temporary directory so the watcher has \
                 a socket to connect to; a test crate, no network",
    },
];

pub fn net_allowance_for<'a>(
    rel: &str,
    code: &str,
    parent: &dyn Fn(&str) -> Option<String>,
) -> Option<&'a NetAllowance> {
    NET_ALLOWED.iter().find(|a| {
        a.file == rel
            && a.line == code.trim()
            && (!a.test_only
                || rel.starts_with("tests/")
                || parent(rel).is_some_and(|text| declared_under_cfg_test(&text, module_name(rel))))
    })
}

/// The files a test-only allowance names: a `#[path]` or `include!` that reaches one of them from shipped code would
/// pull a test fixture, or a spawner, into a shipped binary (#1783).
pub fn protected_files() -> Vec<&'static str> {
    NET_ALLOWED
        .iter()
        .map(|a| a.file)
        .chain(TEST_ONLY_SPAWNERS.iter().copied())
        .chain(TEST_ONLY_LOOPBACK_SERVERS.iter().copied())
        .chain(CLIENT_CONNECTS.iter().map(|c| c.file))
        .chain(SESSION_INBOX.iter().map(|c| c.file))
        .collect()
}

/// The extern declarations the client's Unix socket file may make (#2872): the kernel's record of who is on the other end
/// of a socket it connected to a path on this machine, read before the bearer is sent. They send and receive nothing.
const PEER_CHECK_EXTERNS: [&str; 2] = [
    "an extern declaration of getsockopt",
    "an extern declaration of getpeereid",
];

/// What `net_scan::findings` reports in the file at `rel`, but `std::os::unix::net` and the peer check's extern
/// declarations in the client's Unix socket file.
fn finding_hits(rel: &str, text: &str) -> Vec<(usize, String)> {
    net_scan::findings(text)
        .into_iter()
        .filter(|f| {
            let own =
                f.what == "std::os::unix::net" || PEER_CHECK_EXTERNS.contains(&f.what.as_str());
            !(own && may_connect_unix_socket(rel))
        })
        .map(|f| (f.line, f.what))
        .collect()
}

/// The socket type names of `SOCKETS` the file at `rel` may not name.
fn socket_hits(rel: &str, text: &str) -> Vec<(usize, String)> {
    net_scan::ids(text)
        .into_iter()
        .filter(|(_, name)| SOCKETS.contains(&name.as_str()) && !socket_allowed(rel, name))
        .map(|(line, name)| (line, format!("the socket type {name}")))
        .collect()
}

/// What is wrong with the file a `#[path]` or `include!` names, resolved against `rel`, if anything: it is not Rust (any
/// other extension cannot be read by this guard), it is not there, or it is a protected test-only file.
fn path_target_problem(rel: &str, target: &str, protected: &[&str]) -> Option<String> {
    let resolved = net_scan::resolve_relative(rel, target);
    if !resolved.ends_with(".rs") {
        Some(format!(
            "a #[path] or include! of {resolved}, which is not a Rust file"
        ))
    } else if !manifest(&resolved).is_file() {
        Some(format!(
            "a #[path] or include! of {resolved}, which does not exist"
        ))
    } else if protected.contains(&resolved.as_str()) {
        Some(format!(
            "a #[path] or include! of the test-only file {resolved}"
        ))
    } else {
        None
    }
}

fn path_hits(rel: &str, text: &str) -> Vec<(usize, String)> {
    let protected = protected_files();
    net_scan::path_targets(text)
        .into_iter()
        .filter_map(|(line, target)| {
            path_target_problem(rel, &target, &protected).map(|what| (line, what))
        })
        .collect()
}

/// OS-level network calls and names in one source file (#1771, #1783): what `net_scan::findings` reports, the socket type
/// names of `SOCKETS` (in every file the guard reads, the integration tests too, outside the client connects and the
/// loopback test server), and a `#[path]` or `include!` that names a protected test-only file. A line with an allowance
/// (`NET_ALLOWED`) is not a problem.
pub fn net_problems(rel: &str, text: &str, parent: &dyn Fn(&str) -> Option<String>) -> Vec<String> {
    let lines: Vec<&str> = text.lines().collect();
    let hits = finding_hits(rel, text)
        .into_iter()
        .chain(socket_hits(rel, text))
        .chain(path_hits(rel, text));
    let mut problems: Vec<String> = hits
        .filter_map(|(line, what)| {
            let raw = lines.get(line.wrapping_sub(1)).copied().unwrap_or("");
            net_allowance_for(rel, raw, parent)
                .is_none()
                .then(|| format!("{rel}:{line}: {what}: {}", raw.trim()))
        })
        .collect();
    problems.sort();
    problems.dedup();
    problems
}

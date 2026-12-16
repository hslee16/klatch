//! OS-level network calls (#1781, #1783): the same scanner as the klatch crate's guard, and the exact lines this crate may
//! keep. Not a test file; `no_network.rs` holds the tests.

use super::{DAEMON_ONLY, TEST_CLIENT, is_in};
use crate::scan_common::net_scan;

/// What the scan may keep in this crate: an exact file and an exact line, and why. Nothing else is allowed. The daemon
/// listens on a Unix socket and the loopback listener on a loopback TCP port by design, so the Rust types that do that
/// are governed by the rules in `server_guard` (`SOCKETS`, `DAEMON_NAMES`); what is allowed here is the `libc` and
/// module-path use the type rules cannot see.
pub struct NetAllowance {
    pub file: &'static str,
    pub line: &'static str,
    /// How many times the line occurs in the file (the Linux and the macOS branch may share one).
    pub count: usize,
    pub reason: &'static str,
}

const PEER: &str = "the daemon asks the kernel who is at the other end of a connection it accepted on its own Unix socket \
                    (SO_PEERCRED on Linux, getpeereid and LOCAL_PEERPID on macOS), so it can refuse a peer of another uid \
                    before it reads a byte; the call sends and connects nothing, and the line is part of that one function";

#[rustfmt::skip]
pub const NET_ALLOWED: &[NetAllowance] = &[
    NetAllowance { file: "src/daemon.rs", line: "let a: libc::sockaddr_un = unsafe { std::mem::zeroed() };", count: 1, reason: "a zeroed sockaddr_un read only for the length of its sun_path array (the longest socket path); no socket is made and nothing is called" },
    NetAllowance { file: "src/daemon_peer.rs", line: "let mut c: libc::ucred = unsafe { std::mem::zeroed() };", count: 1, reason: PEER },
    NetAllowance { file: "src/daemon_peer.rs", line: "let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;", count: 1, reason: PEER },
    NetAllowance { file: "src/daemon_peer.rs", line: "libc::getsockopt(", count: 2, reason: PEER },
    NetAllowance { file: "src/daemon_peer.rs", line: "libc::SOL_SOCKET,", count: 1, reason: PEER },
    NetAllowance { file: "src/daemon_peer.rs", line: "libc::SO_PEERCRED,", count: 1, reason: PEER },
    NetAllowance { file: "src/daemon_peer.rs", line: "(&mut c as *mut libc::ucred).cast(),", count: 1, reason: PEER },
    NetAllowance { file: "src/daemon_peer.rs", line: "if unsafe { libc::getpeereid(fd, &mut uid, &mut gid) } != 0 {", count: 1, reason: PEER },
    NetAllowance { file: "src/daemon_peer.rs", line: "let mut len = std::mem::size_of::<libc::pid_t>() as libc::socklen_t;", count: 1, reason: PEER },
    NetAllowance { file: "src/loopback.rs", line: "if libc::socketpair(libc::AF_UNIX, libc::SOCK_STREAM, 0, fds.as_mut_ptr()) != 0 {", count: 1, reason: "connected_pair: two connected local sockets inside the process, the connection type the TLS listener hands the HTTP handlers while it carries the other end's bytes through TLS; unnamed, no address, nothing listens and nothing leaves the process" },
    NetAllowance { file: "tests/wire/client_socket.rs", line: "if said && std::os::unix::net::UnixStream::connect(self.sock()).is_ok() {", count: 1, reason: "an integration test of the Rust client's socket connect (#1095): it probes the path of the daemon it started in its own temporary directory; a local Unix socket, a test crate" },
    NetAllowance { file: "tests/wire/client_socket.rs", line: "use std::os::unix::net::UnixStream;", count: 1, reason: "the replay tests (#2267): they write a recorded identify and request to the daemon they started, over a Unix socket in their own temporary directory; a test crate" },
    NetAllowance { file: "tests/wire/daemon.rs", line: "use std::os::unix::net::UnixStream;", count: 1, reason: "an integration test of the daemon: it connects to the daemon it started on a Unix socket in its own temporary directory; a test crate" },
    NetAllowance { file: "tests/wire/daemon.rs", line: "drop(std::os::unix::net::UnixListener::bind(dir.sock()).unwrap());", count: 1, reason: "the daemon test that leaves a dead socket file behind: it binds and drops a Unix listener in its own temporary directory to make the stale file the daemon must replace" },
    NetAllowance { file: "tests/wire/daemon.rs", line: "let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();", count: 1, reason: "a daemon test that needs a peer which hangs up: a Unix listener in its own temporary directory that accepts one connection and closes it, to test the client against it" },
];

pub fn net_allowance_for(rel: &str, raw_line: &str) -> Option<&'static NetAllowance> {
    NET_ALLOWED
        .iter()
        .find(|a| a.file == rel && a.line == raw_line.trim())
}

/// Files only tests may hold, with the one file that declares each (`#[cfg(test)] #[path = "..."] mod ..;`).
const TEST_ONLY_FILES: &[(&str, &str)] = &[("src/daemon.rs", "src/daemon_tests.rs")];

/// The test-only files a `#[path]` or `include!` must not pull into another file.
pub fn protected_test_files() -> Vec<&'static str> {
    TEST_CLIENT
        .iter()
        .copied()
        .chain(TEST_ONLY_FILES.iter().map(|(_, f)| *f))
        .collect()
}

/// Whether `text` declares `#[path = "target"] mod ..;` exactly once, directly under `#[cfg(test)]`, read from tokens: a
/// comment cannot fake the attribute and a second, unconditional declaration of the same file is not accepted.
pub fn declared_under_cfg_test(text: &str, target: &str) -> bool {
    let decls: Vec<_> = net_scan::path_decls(text)
        .into_iter()
        .filter(|(t, _)| t == target)
        .collect();
    decls.len() == 1 && decls[0].1.iter().any(|a| a == "cfg(test)")
}

/// Whether the `#[path]` or `include!` of `target` in `rel` is the one declaration of a test-only file by its parent.
fn is_parent_declaration(rel: &str, text: &str, target: &str, resolved: &str) -> bool {
    TEST_ONLY_FILES.iter().any(|(parent, file)| {
        *parent == rel && *file == resolved && declared_under_cfg_test(text, target)
    })
}

/// What is wrong with one `#[path]` or `include!` of `target` at `line` of `rel`: a target that is not a Rust file, one
/// that does not exist, or a file that only tests may hold, except the one declaration by its parent.
fn path_problem(rel: &str, text: &str, line: usize, target: &str) -> Option<String> {
    let resolved = net_scan::resolve_relative(rel, target);
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    if !resolved.ends_with(".rs") {
        return Some(format!(
            "{rel}:{line}: a #[path] or include! of {resolved}, which is not a Rust file"
        ));
    }
    if !root.join(&resolved).is_file() {
        return Some(format!(
            "{rel}:{line}: a #[path] or include! of {resolved}, which does not exist"
        ));
    }
    let legit = is_parent_declaration(rel, text, target, &resolved);
    (protected_test_files().contains(&resolved.as_str()) && !legit)
        .then(|| format!("{rel}:{line}: a #[path] or include! of {resolved}"))
}

/// The scanner's findings in `rel` that no allowance covers. `std::os::unix::net` is the daemon's own and is only allowed
/// in the daemon files (`DAEMON_ONLY`); everything else needs an exact entry.
fn finding_problems(rel: &str, text: &str) -> Vec<String> {
    let lines: Vec<&str> = text.lines().collect();
    net_scan::findings(text)
        .into_iter()
        .filter(|f| !(f.what == "std::os::unix::net" && is_in(rel, DAEMON_ONLY)))
        .filter_map(|f| {
            let raw = lines.get(f.line.wrapping_sub(1)).copied().unwrap_or("");
            net_allowance_for(rel, raw)
                .is_none()
                .then(|| format!("{rel}:{}: {}: {}", f.line, f.what, raw.trim()))
        })
        .collect()
}

/// The OS-level network findings of one file that no allowance covers, then its `#[path]` and `include!` problems.
pub fn net_problems(rel: &str, text: &str) -> Vec<String> {
    let paths = net_scan::path_targets(text)
        .into_iter()
        .filter_map(|(line, target)| path_problem(rel, text, line, &target));
    finding_problems(rel, text)
        .into_iter()
        .chain(paths)
        .collect()
}

//! The rules of `no_telemetry.rs`: where the sources are, which file may name which socket type, and which crates and
//! downloads are refused. The tests that hold the crate to these rules are split by responsibility (#1441): `scan_tests`
//! (what the network scan flags), `source_tests` (which files are read), `allowance_tests` (the exact-line allowances and
//! the socket declarations), `program_tests` (the program starts), `repo_tests` (the real manifest, tree and documents)
//! and `rule_tests` (the manifest, installer and dependency-tree rules on planted text). They run as
//! `telemetry_guard::<module>::<test>` in the `no_telemetry` test binary. `allowed` holds the
//! exact-line network allowances and the OS-level scan, `programs` the program starts, `features` the features that keep
//! the client connects out of every default build, `installer` the installer's urls, and `corpus` the planted inputs.

#[cfg(test)]
mod allowance_tests;
pub mod allowed;
pub mod cfg_flag;
pub mod corpus;
pub mod deps;
pub mod features;
pub mod fetch_lines;
#[cfg(test)]
mod gap_tests;
#[cfg(test)]
mod hole_tests;
pub mod holes;
pub mod installer;
pub mod installer_calls;
pub mod pipes;
#[cfg(test)]
mod program_tests;
pub mod programs;
#[cfg(test)]
mod repo_tests;
#[cfg(test)]
mod rule_tests;
#[cfg(test)]
mod scan_tests;
#[cfg(test)]
mod shapes_1892;
#[cfg(test)]
mod shapes_1894;
#[cfg(test)]
mod shapes_1895;
mod shapes_1899;
mod shapes_1911;
mod shapes_1926;
pub mod shell;
#[cfg(test)]
mod shell_tests;
#[cfg(test)]
mod source_tests;
#[cfg(test)]
mod survivors_2065;

use std::path::{Path, PathBuf};

use crate::net_scan;

pub use features::{
    client_feature_problems, feature_bodies, feature_bodies_of, jev_http_problems,
    jev_http_problems_of,
};
pub use installer::installer_url_problems;
pub use pipes::pipes_a_download_into_a_shell;

/// A parent that declares nothing (a throwaway source has no parent).
#[cfg(test)]
pub fn never(_: &str) -> Option<String> {
    None
}

pub fn repo(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(rel)
}

pub fn manifest(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(rel)
}

/// The path of a source file relative to the crate.
pub fn rel_of(path: &Path) -> String {
    path.strip_prefix(env!("CARGO_MANIFEST_DIR"))
        .unwrap()
        .display()
        .to_string()
}

pub fn walk_rs(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    for p in read.flatten().map(|e| e.path()) {
        if p.is_dir() {
            walk_rs(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// Everything Rust that this crate builds or runs: `src`, `build.rs` (which runs on the machine of whoever installs it),
/// `tests` and `fuzz` (#1783), and every Rust file a `#[path]` or `include!` of them names, wherever it is (#1869). Only
/// the build output is skipped, where cargo puts it (`net_scan::crate_sources`); a directory named `target` under `src` is
/// source and is read.
pub fn all_sources() -> Vec<(PathBuf, String)> {
    let crate_files = net_scan::crate_sources(&manifest(""))
        .into_iter()
        .map(|p| {
            let text = std::fs::read_to_string(&p).unwrap();
            (rel_of(&p), text)
        })
        .collect();
    let read = |rel: &str| {
        rel.ends_with(".rs")
            .then(|| std::fs::read_to_string(manifest(rel)).ok())
            .flatten()
    };
    with_included(crate_files, &read)
        .into_iter()
        .map(|(rel, text)| (manifest(&rel), text))
        .collect()
}

/// `sources` and every file a `#[path]` or `include!` of them names, however deep (#1869): the worklist is shared with the
/// `klatch-server` guard in `net_scan` (#1882).
pub fn with_included(
    sources: Vec<(String, String)>,
    read: &dyn Fn(&str) -> Option<String>,
) -> Vec<(String, String)> {
    net_scan::with_included(sources, read)
}

/// The module a file declares: its file name without `.rs`.
pub fn module_name(rel: &str) -> &str {
    rel.rsplit('/')
        .next()
        .and_then(|f| f.strip_suffix(".rs"))
        .unwrap_or("")
}

/// The text of the file that declares the module at `rel` (`src/a/b.rs` is declared in `src/a.rs` or `src/a/mod.rs`),
/// for the first of them that exists.
pub fn parent_text(rel: &str) -> Option<String> {
    let (dir, _) = rel.rsplit_once('/')?;
    [format!("{dir}.rs"), format!("{dir}/mod.rs")]
        .iter()
        .find_map(|p| std::fs::read_to_string(manifest(p)).ok())
}

/// Whether `text` declares `mod name;` exactly once, directly under `#[cfg(test)]` (other attributes may sit between them),
/// read from tokens: a comment, a string or odd spacing cannot fake it, and a second declaration of the module is refused.
pub fn declared_under_cfg_test(text: &str, name: &str) -> bool {
    net_scan::declared_under_cfg_test(text, name)
}

/// Whether the file at `rel` is listed in `files` by its exact path and `parent` (the declaring file) declares it under
/// `#[cfg(test)]`.
pub fn listed_and_test_only(
    rel: &str,
    files: &[&str],
    parent: &dyn Fn(&str) -> Option<String>,
) -> bool {
    files.contains(&rel)
        && parent(rel).is_some_and(|text| declared_under_cfg_test(&text, module_name(rel)))
}

/// Test-only modules that may open a loopback socket: the unit tests of the optional real Jev transport (`jev-http`,
/// #871) start a server on 127.0.0.1 inside the test and talk to it, so the transport can be tested without leaving the
/// machine. Exact paths, and each must be declared `#[cfg(test)] mod name;` in its parent so it is never part of a
/// shipped binary. The transport itself (`src/jev/http.rs`) names no socket type and is not exempt. The second entry is the
/// stand-in server of the Rust HTTP client's differential tests (#1441): it listens on 127.0.0.1 inside the test, so the
/// reader and the post retry can be driven by scripted replies; the client itself (`src/client/http.rs`) still listens for
/// nothing.
pub const TEST_ONLY_LOOPBACK_SERVERS: &[&str] =
    &["src/jev/http/tests.rs", "src/client/http/stream_tests.rs"];

pub fn may_open_loopback_socket(rel: &str) -> bool {
    listed_and_test_only(rel, TEST_ONLY_LOOPBACK_SERVERS, &parent_text)
}

/// A client connect that is allowed in one file only: the file, the socket type it alone may name, the module name its
/// parent declares it as, the attribute that declaration must carry, and the feature that turns it on. The feature is in
/// no default feature (see `the_client_socket_is_in_no_default_feature` and `the_client_http_is_in_no_default_feature`),
/// so the shipped binary never contains the file.
pub struct ClientConnect {
    pub file: &'static str,
    pub socket: &'static str,
    pub module: &'static str,
    pub attr: &'static str,
    pub feature: &'static str,
}

/// `src/client/socket.rs` is the one file that may name `UnixStream` (and no other socket type): the Rust client's
/// connect to the klatch-server daemon over a local Unix socket (#1095). It connects to a path on this machine and listens
/// for nothing. It is allowed only while its parent declares it `mod socket;` directly under
/// `#[cfg(all(unix, feature = "client-socket"))]`.
///
/// `src/client/http.rs` is the one file that may name `TcpStream` (and no other socket type): the Rust client's connect
/// to `klatch-server http` (#1122). It connects to a loopback port and listens for nothing (the url is checked before a
/// socket is opened). It is allowed only while its parent declares it `mod http;` directly under
/// `#[cfg(feature = "client-http")]`. It names no other socket type, and no resolver (`ToSocketAddrs`, `lookup_host`).
pub const CLIENT_CONNECTS: &[ClientConnect] = &[
    ClientConnect {
        file: "src/client/socket.rs",
        socket: "UnixStream",
        module: "socket",
        attr: "cfg(all(unix, feature = \"client-socket\"))",
        feature: "client-socket",
    },
    ClientConnect {
        file: "src/client/http.rs",
        socket: "TcpStream",
        module: "http",
        attr: "cfg(feature = \"client-http\")",
        feature: "client-http",
    },
];

/// Whether the file at `rel` is the client connect that may name `socket`, declared the one way that keeps it optional.
fn client_may_name(rel: &str, socket: &str) -> bool {
    CLIENT_CONNECTS.iter().any(|c| {
        c.file == rel
            && c.socket == socket
            && parent_text(rel)
                .is_some_and(|text| net_scan::declared_with_attr(&text, c.module, c.attr))
    })
}

/// A connect that is in every build, the only one: the inbox of the member's own Claude Code session (#3168, owner decision
/// 2026-12-21). `src/commands/wake_inbox.rs` may name `UnixStream` (no other socket type) to write one user message to the
/// path in the environment variable `env`, which Claude Code sets for the hooks of a session. It connects to that path on
/// this machine, never opens a listener and names no path of its own; no network is involved. A new entry needs this
/// list, a review and the count in `the_session_inbox_connect_is_one_file_...` to change.
pub struct SessionInbox {
    pub file: &'static str,
    pub socket: &'static str,
    pub env: &'static str,
}

pub const SESSION_INBOX: &[SessionInbox] = &[SessionInbox {
    file: "src/commands/wake_inbox.rs",
    socket: "UnixStream",
    env: "CLAUDE_CODE_MESSAGING_SOCKET",
}];

fn inbox_may_name(rel: &str, socket: &str) -> bool {
    SESSION_INBOX
        .iter()
        .any(|c| c.file == rel && c.socket == socket)
}

pub fn may_connect_unix_socket(rel: &str) -> bool {
    client_may_name(rel, "UnixStream") || inbox_may_name(rel, "UnixStream")
}

pub fn may_connect_tcp(rel: &str) -> bool {
    client_may_name(rel, "TcpStream")
}

pub const SOCKETS: [&str; 9] = [
    "TcpStream",
    "TcpListener",
    "UdpSocket",
    "UnixStream",
    "UnixListener",
    "UnixDatagram",
    "TcpSocket",
    "UnixSeqpacket",
    "UnixSeqpacketListener",
];

/// Whether the file at `rel` is allowed to name this socket type.
pub fn socket_allowed(rel: &str, socket: &str) -> bool {
    may_open_loopback_socket(rel) || client_may_name(rel, socket) || inbox_may_name(rel, socket)
}

/// The `std::net` items that only a socket user, or a resolver, needs.
const STD_NET_SOCKET_ITEMS: &[&str] = &[
    "TcpStream",
    "TcpListener",
    "UdpSocket",
    "ToSocketAddrs",
    "lookup_host",
];

/// What a path out of `std::net` names that only a socket user needs, if anything. The client's HTTP file names
/// `TcpStream` and nothing else of the kind.
pub fn std_net_socket_item(rel: &str, segs: &[String]) -> Option<&'static str> {
    STD_NET_SOCKET_ITEMS.iter().copied().find(|item| {
        segs.iter().any(|s| s == item) && !(*item == "TcpStream" && may_connect_tcp(rel))
    })
}

/// The lines of the `std::net` paths of `src` that name a socket item (see `std_net_socket_item`).
pub fn std_net_socket_paths(rel: &str, src: &str) -> Vec<usize> {
    net_scan::path_uses(src)
        .iter()
        .filter(|p| p.segs.len() >= 2 && p.segs[..2] == ["std", "net"])
        .filter(|p| std_net_socket_item(rel, &p.segs).is_some())
        .map(|p| p.line)
        .collect()
}

/// The crates that open network connections, resolve names or speak TLS: none may be in klatch's dependency tree.
pub const NETWORK: &[&str] = &[
    "reqwest",
    "hyper",
    "hyper-util",
    "h2",
    "ureq",
    "curl",
    "curl-sys",
    "isahc",
    "attohttpc",
    "surf",
    "minreq",
    "tungstenite",
    "tokio-tungstenite",
    "tokio",
    "async-std",
    "smol",
    "mio",
    "socket2",
    "rustls",
    "native-tls",
    "openssl",
    "quinn",
    "hickory-resolver",
    "trust-dns-resolver",
    "reqwest-middleware",
    "nix",
    "rustix",
];

/// The crate names of a `cargo tree --prefix none` listing: the first word of each line.
pub fn tree_crates(tree: &str) -> Vec<&str> {
    tree.lines()
        .filter_map(|l| l.split_whitespace().next())
        .collect()
}

/// The `NETWORK` crates among `deps`.
pub fn network_crates_in(deps: &[&str]) -> Vec<&'static str> {
    NETWORK
        .iter()
        .copied()
        .filter(|n| deps.contains(n))
        .collect()
}

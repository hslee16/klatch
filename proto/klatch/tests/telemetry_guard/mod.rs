//! The rules of `no_telemetry.rs`: where the sources are, which file may name which socket type, and the features that
//! keep the client connects out of every default build. Not a test file; the tests that hold the crate to these rules are
//! in `no_telemetry.rs`. `allowed` holds the exact-line network allowances and the OS-level scan, `programs` the program
//! starts, and `corpus` the planted sources the scans must flag.

pub mod allowed;
pub mod corpus;
pub mod programs;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::net_scan;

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

/// Whether a line of a manifest is neither a comment nor blank.
fn is_content(t: &str) -> bool {
    !t.starts_with('#') && !t.is_empty()
}

/// The lines of the `[features]` section of this crate's Cargo.toml, without comments and blank lines.
fn feature_lines(toml: &str) -> Vec<&str> {
    let mut in_features = false;
    let mut out = Vec::new();
    for t in toml.lines().map(str::trim) {
        if t.starts_with('[') {
            in_features = t == "[features]";
        } else if in_features && is_content(t) {
            out.push(t);
        }
    }
    out
}

/// The body of each feature of a Cargo.toml, by name (a feature may span several lines).
pub fn feature_bodies_of(toml: &str) -> BTreeMap<String, String> {
    let mut current = String::new();
    let mut bodies = BTreeMap::<String, String>::new();
    for t in feature_lines(toml) {
        let (name, rest) = t.split_once('=').unzip();
        if let Some(name) = name {
            current = name.trim().to_string();
        }
        bodies
            .entry(current.clone())
            .or_default()
            .push_str(rest.unwrap_or(t));
    }
    bodies
}

/// The body of each feature in this crate's Cargo.toml, by name.
pub fn feature_bodies() -> BTreeMap<String, String> {
    let toml = std::fs::read_to_string(manifest("Cargo.toml")).unwrap();
    let bodies = feature_bodies_of(&toml);
    assert!(!bodies.is_empty(), "a features section");
    bodies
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
/// `tests` and `fuzz` (#1783). Only the build output is skipped, where cargo puts it (`net_scan::crate_sources`); a
/// directory named `target` under `src` is source and is read.
pub fn all_sources() -> Vec<(PathBuf, String)> {
    net_scan::crate_sources(&manifest(""))
        .into_iter()
        .map(|p| {
            let text = std::fs::read_to_string(&p).unwrap();
            (p, text)
        })
        .collect()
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
/// shipped binary. The transport itself (`src/jev/http.rs`) names no socket type and is not exempt.
pub const TEST_ONLY_LOOPBACK_SERVERS: &[&str] = &["src/jev/http/tests.rs"];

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

pub fn may_connect_unix_socket(rel: &str) -> bool {
    client_may_name(rel, "UnixStream")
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
    may_open_loopback_socket(rel) || client_may_name(rel, socket)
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

/// The features of `bodies` that turn on `feature`, among `names` (or among every other feature, when `names` is empty).
fn features_turning_on(
    bodies: &BTreeMap<String, String>,
    feature: &str,
    names: &[&str],
) -> Vec<String> {
    let judged = |name: &str| {
        if names.is_empty() {
            name != feature
        } else {
            names.contains(&name)
        }
    };
    bodies
        .iter()
        .filter(|(name, body)| judged(name) && body.contains(feature))
        .map(|(name, body)| format!("{name} turns on {feature}: {body}"))
        .collect()
}

/// What is wrong with how a feature of `bodies` treats the client feature `feature`: one of the features `names` (or every
/// other feature, when `names` is empty) turns it on or is missing, or it brings in more than the client.
pub fn client_feature_problems(
    bodies: &BTreeMap<String, String>,
    feature: &str,
    names: &[&str],
) -> Vec<String> {
    let mut out = features_turning_on(bodies, feature, names);
    let missing = names.iter().filter(|name| !bodies.contains_key(**name));
    out.extend(missing.map(|name| format!("no feature {name}")));
    let body = bodies.get(feature);
    if body.is_none_or(|b| b.trim() != "[\"client\"]") {
        out.push(format!(
            "{feature} brings in more than the client: {body:?}"
        ));
    }
    out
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

/// Whether a line fetches a script and pipes it into a shell.
pub fn pipes_a_download_into_a_shell(line: &str) -> bool {
    let piped = ["| sh", "| bash", "|sh", "|bash"]
        .iter()
        .any(|p| line.contains(p));
    let fetches = line.contains("curl") || line.contains("wget");
    piped && fetches
}

fn is_github_host(host: &str) -> bool {
    host == "github.com" || host == "api.github.com" || host.starts_with('$')
}

/// What is wrong with the urls of an installer script: a host that is not GitHub, or plain http.
pub fn installer_url_problems(script: &str) -> Vec<String> {
    let mut out = Vec::new();
    for word in script.split(|c: char| c.is_whitespace() || "\"'()<>".contains(c)) {
        let Some(rest) = word
            .strip_prefix("https://")
            .or_else(|| word.strip_prefix("http://"))
        else {
            continue;
        };
        let host = rest.split(['/', ':']).next().unwrap();
        if !is_github_host(host) {
            out.push(format!("install.sh mentions another host: {word}"));
        }
        if !word.starts_with("https://") {
            out.push(format!("install.sh uses plain http: {word}"));
        }
    }
    out
}

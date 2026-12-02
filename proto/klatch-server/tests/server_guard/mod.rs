//! The rules of `no_network.rs`: which file may name which socket type, which calls are judged from tokens, and what one
//! line or one file may not do. Not a test file; the tests that hold the server to these rules are in `no_network.rs`.

pub mod allowed;
pub mod checks;
pub mod corpus;
mod shipped;

use crate::scan_common::{code_of, net_scan};

/// The one source file that may name the socket types and open a listener (#1058): the loopback listener, which refuses
/// every address but 127.0.0.1 and ::1, and (#108) the policy-checked bind of the mutual TLS listener. Phases 3 and 4 and
/// the TLS listener reuse it; no other file gets this allowance. `tls.rs` and `wire_https.rs` name only the `Stream` and
/// `Listener` aliases and `loopback::connected_pair`, never a socket type.
pub const LOOPBACK_ONLY: &[&str] = &["src/loopback.rs"];

/// The one source file that may name the Unix socket types and the kernel's peer-credential calls (#102): the daemon,
/// which listens on one Unix socket in a directory only its user can write to and closes a peer of another uid before it
/// reads a byte. TCP stays out of it (the `SOCKETS` rule applies to it).
pub const DAEMON_ONLY: &[&str] = &["src/daemon.rs", "src/daemon_peer.rs", "src/daemon_tests.rs"];

/// What only the daemon module may name.
const DAEMON_NAMES: &[&str] = &[
    "UnixListener",
    "UnixStream",
    "std::os::unix::net",
    "getsockopt",
    "getpeereid",
    "SO_PEERCRED",
    "LOCAL_PEERPID",
];

/// The one source file that may connect a client socket: the tests of the loopback listener, which connect to a listener
/// they started themselves on a loopback port the system chose. Nothing else may connect, in any file.
pub const TEST_CLIENT: &[&str] = &["src/loopback_tests.rs"];

/// Socket types and the network module: only the loopback module (and, for a client, its tests) may name them.
const SOCKETS: &[&str] = &["TcpStream", "TcpListener", "std::net", "SocketAddr"];

/// Never anywhere, not even in the loopback module: datagram and unix sockets, name resolution, an HTTP client, an
/// all-interfaces address.
const NEVER: &[&str] = &[
    "UdpSocket",
    "UnixDatagram",
    "ToSocketAddrs",
    "ureq",
    "reqwest",
    "hyper",
    "UNSPECIFIED",
];

/// Programs this crate may start by literal name: none. (The `klatch` library starts git, ps and the keystores for the
/// member setup; that is the library's own audit.)
const PROGRAMS: &[&str] = &[];

/// The types a TCP connection is made through: the std type and the `loopback::Stream` alias of it (`pub type Stream =
/// TcpStream`).
const TCP_STREAMS: &[&str] = &["TcpStream", "Stream"];

/// The types a TCP listener is made through: the std type and the `loopback::Listener` alias of it.
pub const TCP_LISTENERS: &[&str] = &["TcpListener", "Listener"];

/// The only files that may name rustls: the handshake and configuration, and the pump of an established connection.
const TLS_MODULES: &[&str] = &[
    "src/tls.rs",
    "src/tls_bridge.rs",
    "src/tls_crl.rs",
    "src/crl_sig.rs",
    // the tests of tls_crl.rs, split out for the line cap (#1689): they build a rustls error to classify
    "src/tls_crl_log_tests.rs",
    "src/tls_crl_unit_tests.rs",
    // names rustls_pki types to build CRLs (#1796)
    "src/shown_path_tests.rs",
];

/// Names that skip or weaken a check: none may appear in the source, in any file. (A test file may build a client that
/// trusts its own throwaway CA; that is `tests/`, not `src/`.)
const SKIPS: &[&str] = &[
    "dangerous()",
    "danger::",
    "with_no_client_auth",
    "allow_unauthenticated",
    "NoClientAuth",
    "ServerCertVerifier",
    "ClientCertVerifier",
    "AllowAnyAnonymousClient",
    "with_cert_resolver",
    "verify_hostname",
    "SKIP_VERIFY",
];

/// The names of `set` that `code` contains.
fn found<'a>(code: &'a str, set: &'a [&'a str]) -> impl Iterator<Item = &'a str> + 'a {
    set.iter().copied().filter(move |name| code.contains(name))
}

pub fn is_in(rel: &str, files: &[&str]) -> bool {
    files.contains(&rel)
}

/// Whether `rel` is in any of the file lists of `groups`.
fn is_in_any(rel: &str, groups: &[&[&str]]) -> bool {
    groups.iter().any(|files| is_in(rel, files))
}

/// Socket types and `std::net` outside the loopback module and its tests.
fn socket_problems(rel: &str, code: &str, at: &str) -> Vec<String> {
    if is_in_any(rel, &[LOOPBACK_ONLY, TEST_CLIENT]) {
        return Vec::new();
    }
    // `std::net::Shutdown` is what `UnixStream::shutdown` takes: not a network type
    let net_code = code.replace("std::net::Shutdown", "");
    found(&net_code, SOCKETS)
        .map(|s| format!("{at}: uses {s}"))
        .collect()
}

/// The Unix socket names and peer-credential calls outside the daemon module.
fn daemon_name_problems(rel: &str, code: &str, at: &str) -> Vec<String> {
    if is_in(rel, DAEMON_ONLY) {
        return Vec::new();
    }
    found(code, DAEMON_NAMES)
        .map(|s| format!("{at}: uses {s} outside the daemon module"))
        .collect()
}

/// The Unix socket names and peer-credential calls outside the daemon module, and the names never allowed anywhere.
fn name_problems(rel: &str, code: &str, at: &str) -> Vec<String> {
    let never = found(code, NEVER).map(|s| format!("{at}: uses {s}"));
    daemon_name_problems(rel, code, at)
        .into_iter()
        .chain(never)
        .collect()
}

/// Everything one line of source may not do.
pub fn line_problems(rel: &str, code: &str, at: &str) -> Vec<String> {
    let mut problems = socket_problems(rel, code, at);
    problems.extend(name_problems(rel, code, at));
    problems
}

/// A socket call judged from tokens: a call of `method` on any of `types` (or a name the file gives one of them) is a
/// problem in every file outside the `exempt` lists.
struct CallRule {
    types: &'static [&'static str],
    method: &'static str,
    exempt: &'static [&'static [&'static str]],
    what: &'static str,
}

const OUTBOUND: &str = "opens an outbound connection";

/// A connect is allowed only in the loopback listener's own tests; the daemon probes its own Unix path; no listener but
/// the one in `bind_loopback`.
const CALL_RULES: &[CallRule] = &[
    CallRule {
        types: TCP_STREAMS,
        method: "connect",
        exempt: &[TEST_CLIENT],
        what: OUTBOUND,
    },
    CallRule {
        types: TCP_STREAMS,
        method: "connect_timeout",
        exempt: &[TEST_CLIENT],
        what: OUTBOUND,
    },
    CallRule {
        types: &["UnixStream"],
        method: "connect",
        exempt: &[TEST_CLIENT, DAEMON_ONLY],
        what: OUTBOUND,
    },
    CallRule {
        types: TCP_LISTENERS,
        method: "bind",
        exempt: &[LOOPBACK_ONLY],
        what: "binds a listener outside the loopback module",
    },
];

/// The lines of `text` that break `rule`, unless `rel` is exempt from it.
fn call_rule_problems(rule: &CallRule, rel: &str, text: &str) -> Vec<(usize, String)> {
    if is_in_any(rel, rule.exempt) {
        return Vec::new();
    }
    net_scan::assoc_calls_aliased(text, rule.types, rule.method)
        .into_iter()
        .map(|line| (line, rule.what.to_string()))
        .collect()
}

/// What one way of starting a program is, unless it starts one of `PROGRAMS` by its literal name.
fn program_problem(u: net_scan::CommandUse) -> Option<(usize, String)> {
    match u {
        net_scan::CommandUse::Call {
            program: Some(p), ..
        } if PROGRAMS.contains(&p.as_str()) => None,
        net_scan::CommandUse::Call {
            line,
            program: Some(p),
            ..
        } => Some((line, format!("runs {p}"))),
        net_scan::CommandUse::Call {
            line,
            program: None,
            ..
        } => Some((line, "runs a program chosen at run time".to_string())),
        net_scan::CommandUse::Indirect { line, what } => Some((line, what)),
    }
}

/// No program is started, by any route: every start and every naming of the process `Command` type.
fn program_problems(text: &str) -> Vec<(usize, String)> {
    let starts = net_scan::command_uses(text)
        .into_iter()
        .filter_map(program_problem);
    let named = net_scan::ids(text)
        .into_iter()
        .filter(|(_, name)| name == "Command")
        .map(|(line, _)| (line, "names the process Command type".to_string()));
    starts.chain(named).collect()
}

/// The socket calls and the program starts of a file, read from tokens (#1783): `TcpStream :: connect`, `<TcpStream>::connect`
/// and the `loopback::Stream` alias of it, `connect_timeout`, the same for `bind` on `TcpListener` and its alias
/// `Listener`, whatever the spacing and the lines, and every way to start a program.
pub fn token_problems(rel: &str, text: &str) -> Vec<String> {
    let mut problems: Vec<String> = CALL_RULES
        .iter()
        .flat_map(|rule| call_rule_problems(rule, rel, text))
        .chain(program_problems(text))
        .map(|(line, what)| format!("{rel}:{line}: {what}"))
        .collect();
    problems.sort();
    problems.dedup();
    problems
}

/// Every problem of one source file: the line scans of each line, then the token scans of the whole file.
pub fn file_problems(rel: &str, text: &str) -> Vec<String> {
    text.lines()
        .enumerate()
        .flat_map(|(n, line)| line_problems(rel, code_of(line), &format!("{rel}:{}", n + 1)))
        .chain(token_problems(rel, text))
        .collect()
}

/// The text of the function that starts at `signature` in `text`, up to the next top-level closing brace.
pub fn function<'a>(text: &'a str, signature: &str) -> &'a str {
    let start = text
        .find(signature)
        .unwrap_or_else(|| panic!("{signature}"));
    text[start..].split("\n}\n").next().unwrap()
}

/// The text of a source file with the items a `#[cfg(test)]` gates blanked out, wherever they stand (#1833): what the tests
/// of a module name is not what the server could do, but code that follows a test module or a test function is shipped.
/// A line keeps its place (a blank line stands for a gated one), so line numbers are those of the file. A line that holds
/// both a gated and a shipped token is kept.
pub fn shipped_code(text: &str) -> String {
    let tokens = net_scan::tokenize(text);
    let ranges = net_scan::test_item_ranges(&tokens);
    let mut has_shipped = std::collections::BTreeSet::new();
    let mut has_gated = std::collections::BTreeSet::new();
    for (k, tok) in tokens.iter().enumerate() {
        if ranges.iter().any(|&(first, last)| first <= k && k <= last) {
            has_gated.insert(tok.line);
        } else {
            has_shipped.insert(tok.line);
        }
    }
    text.lines()
        .enumerate()
        .map(|(n, line)| {
            let gated_only = has_gated.contains(&(n + 1)) && !has_shipped.contains(&(n + 1));
            if gated_only { "" } else { line }
        })
        .collect::<Vec<&str>>()
        .join("\n")
}

/// What is wrong with the shipped code of `src/daemon.rs`: more than one Unix listener or probe, or a name that opens a
/// network socket.
pub fn daemon_problems(text: &str) -> Vec<String> {
    let shipped = shipped_code(text);
    let code: Vec<&str> = shipped.lines().map(code_of).collect();
    let code_text = code.join("\n");
    let unix_calls =
        |ty: &str, method: &str| net_scan::assoc_calls_aliased(&code_text, &[ty], method).len();
    let mut out = Vec::new();
    for (what, ty, method) in [
        ("listener", "UnixListener", "bind"),
        ("probe", "UnixStream", "connect"),
    ] {
        let n = unix_calls(ty, method);
        if n != 1 {
            out.push(format!("src/daemon.rs has {n} {what}s, not one"));
        }
    }
    out.extend(forbidden_name_problems("src/daemon.rs", &shipped));
    out
}

/// The network names the daemon module may not hold in its shipped code `shipped`, for the file `rel`.
fn forbidden_name_problems(rel: &str, shipped: &str) -> Vec<String> {
    [
        "TcpListener",
        "TcpStream",
        "TcpSocket",
        "0.0.0.0",
        "SocketAddr",
    ]
    .into_iter()
    .filter(|forbidden| shipped.lines().any(|l| code_of(l).contains(forbidden)))
    .map(|forbidden| format!("{rel} names {forbidden}"))
    .collect()
}

/// What is wrong with the shipped code of `src/daemon_peer.rs`, which is exempt from the name checks like the rest of the
/// daemon module (#1787 7): it reads the credentials of a stream the daemon hands it, so it may not bind a Unix listener
/// or connect a Unix socket at all, and it names no network socket.
pub fn peer_problems(text: &str) -> Vec<String> {
    let shipped = shipped_code(text);
    let mut out = Vec::new();
    for (what, ty, method) in [
        ("listener", "UnixListener", "bind"),
        ("connect", "UnixStream", "connect"),
    ] {
        let n = net_scan::assoc_calls_aliased(&shipped, &[ty], method).len();
        if n != 0 {
            out.push(format!("src/daemon_peer.rs has {n} Unix {what}s, not none"));
        }
    }
    out.extend(forbidden_name_problems("src/daemon_peer.rs", &shipped));
    out
}

/// What one line of shipped code may not name: rustls outside the TLS modules, and a way to skip a check anywhere (the
/// usage text and the help of a `_tests.rs` file may say there is no such option; code may not name one).
fn tls_line_problems(rel: &str, code: &str, at: &str) -> Vec<String> {
    let rustls = (code.contains("rustls") && !TLS_MODULES.contains(&rel))
        .then(|| format!("{at}: names rustls outside the TLS modules"));
    let skips = SKIPS
        .iter()
        .filter(|skip| code.contains(*skip) && !rel.ends_with("_tests.rs"))
        .map(|skip| format!("{at}: names {skip}"));
    rustls.into_iter().chain(skips).collect()
}

/// The rustls and skip problems of one source file, its test module left out.
pub fn tls_problems(rel: &str, text: &str) -> Vec<String> {
    shipped_code(text)
        .lines()
        .enumerate()
        .flat_map(|(n, line)| tls_line_problems(rel, code_of(line), &format!("{rel}:{}", n + 1)))
        .collect()
}

/// How many lines of shipped code, in every source file, contain `needle`.
pub fn count_in_shipped_code(sources: &[(String, String)], needle: &str) -> usize {
    sources
        .iter()
        .map(|(_, text)| {
            shipped_code(text)
                .lines()
                .map(code_of)
                .filter(|l| l.contains(needle))
                .count()
        })
        .sum()
}

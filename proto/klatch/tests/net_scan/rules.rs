//! What the scan reports in any file (`findings`): the dangerous `libc` names, the other network APIs, resolvers, run time
//! symbol lookups, inline assembly, `#[link_name]`, `extern` declarations, attributes never closed, and the process
//! module under another name.

use std::collections::BTreeSet;

use super::lex::{Kind, Tok, close_checked, close_of, id, is_p, tokenize};
use super::paths::{PathUse, paths, starts_with};

/// The `libc` calls that make, connect, bind, listen on, accept on, send or receive through a socket, or resolve a name.
pub const LIBC_NET_CALLS: &[&str] = &[
    "socket",
    "socketpair",
    "connect",
    "connectx",
    "bind",
    "listen",
    "accept",
    "accept4",
    "paccept",
    "sendto",
    "sendmsg",
    "sendmsg_x",
    "sendmmsg",
    "recvfrom",
    "recvmsg",
    "recvmsg_x",
    "recvmmsg",
    "send",
    "recv",
    "getaddrinfo",
    "getnameinfo",
    "gethostbyname",
    "gethostbyaddr",
    "getsockname",
    "getpeername",
    "getpeereid",
    "setsockopt",
    "getsockopt",
    "shutdown",
    "getifaddrs",
    "freeifaddrs",
    "if_nameindex",
    "res_init",
    "res_query",
    "res_search",
    "gethostbyname2",
    "gethostbyname_r",
    "gethostbyname2_r",
    "gethostbyaddr_r",
    "getservbyname",
    "getservbyport",
    "res_ninit",
    "res_nquery",
    "res_nsearch",
    "sendfile",
    "syscall",
];

/// The `libc` calls that start a program.
pub const LIBC_SPAWN_CALLS: &[&str] = &[
    "execv",
    "execve",
    "execvp",
    "execvpe",
    "execveat",
    "execl",
    "execle",
    "execlp",
    "fexecve",
    "system",
    "popen",
    "posix_spawn",
    "posix_spawnp",
];

/// `libc` names that only a socket user needs, by prefix: address families, socket types, protocols, option levels and
/// options, message flags, interface requests, netlink, system call numbers, and the address and message structs.
pub const LIBC_NET_PREFIXES: &[&str] = &[
    "AF_",
    "PF_",
    "SOCK_",
    "IPPROTO_",
    "SOL_",
    "SO_",
    "MSG_",
    "INADDR_",
    "NETLINK_",
    "SIOC",
    "SYS_",
    "sockaddr",
    "in_addr",
    "in6_addr",
    "addrinfo",
    "msghdr",
    "cmsghdr",
    "ip_mreq",
    "ipv6_mreq",
    "ifaddrs",
    "ifreq",
];

/// `libc` names that only a socket user needs, whole.
pub const LIBC_NET_NAMES: &[&str] = &["socklen_t", "sa_family_t", "in_port_t", "ucred"];

/// Modules and crates of other network APIs: a path starting with these segments.
pub const NET_MODULES: &[&[&str]] = &[
    &["nix", "sys", "socket"],
    &["rustix", "net"],
    &["socket2"],
    &["tokio", "net"],
    &["mio", "net"],
    &["async_std", "net"],
    &["smol", "net"],
];

/// Names that look a host up or turn a name into an address.
pub const RESOLVERS: &[&str] = &[
    "getaddrinfo",
    "gethostbyname",
    "gethostbyname2",
    "getnameinfo",
    "getservbyname",
    "to_socket_addrs",
    "ToSocketAddrs",
    "lookup_host",
];

/// Names that look a symbol up at run time (a way to reach a call no path names).
pub const DYNAMIC_LOOKUP: &[&str] = &["dlsym", "dlvsym", "dlopen"];

const SOCKET_NAME: &str = "a socket name";
const MACRO_NAME: &str = "a name a macro fills in";

fn dangerous_libc_name(name: &str) -> Option<&'static str> {
    if LIBC_NET_CALLS.contains(&name) {
        Some("a network or raw system call")
    } else if LIBC_SPAWN_CALLS.contains(&name) {
        Some("a program start")
    } else if LIBC_NET_NAMES.contains(&name)
        || LIBC_NET_PREFIXES.iter().any(|p| name.starts_with(p))
    {
        Some(SOCKET_NAME)
    } else if name.starts_with('$') {
        Some(MACRO_NAME)
    } else {
        None
    }
}

/// One thing the scan found: the line and what.
#[derive(Debug, Clone, PartialEq)]
pub struct Finding {
    pub line: usize,
    pub what: String,
}

fn finding(line: usize, what: impl Into<String>) -> Finding {
    Finding {
        line,
        what: what.into(),
    }
}

/// The names `libc` goes by in this file: `libc` itself and every alias.
fn libc_roots(paths: &[PathUse]) -> BTreeSet<String> {
    let aliases = paths
        .iter()
        .filter(|p| p.import && p.segs.len() == 1 && p.segs[0] == "libc")
        .filter_map(|p| p.alias.clone());
    std::iter::once("libc".to_string()).chain(aliases).collect()
}

/// The segments of `segs` after a leading `crate`, `self` or `super` (`super::libc::connect` is `libc::connect`).
fn past_module_prefix(segs: &[String]) -> &[String] {
    let n = segs
        .iter()
        .take_while(|s| matches!(s.as_str(), "crate" | "self" | "super"))
        .count();
    &segs[n..]
}

/// A path through `libc` (or an alias of it) to a dangerous name, or a glob of it, also when it starts with `crate::`,
/// `self::` or `super::`. Importing `libc` itself is not one, unless it is `pub` (a re-export another file can name).
fn libc_finding(p: &PathUse, roots: &BTreeSet<String>) -> Option<Finding> {
    let segs = past_module_prefix(&p.segs);
    let first = segs.first().map(String::as_str).unwrap_or("");
    let plain_import = p.import && segs.len() == 1 && !p.glob;
    if !roots.contains(first) {
        return None;
    }
    if plain_import {
        return (p.public && first == "libc").then(|| finding(p.line, "a pub re-export of libc"));
    }
    if p.glob && segs.len() == 1 {
        return Some(finding(p.line, "a glob import of libc"));
    }
    let name = segs.get(1)?;
    let kind = dangerous_libc_name(name)?;
    Some(finding(p.line, format!("libc::{name}, {kind}")))
}

/// A path whose first segment a macro fills in (`$a::$b()`): the crate it names is not read.
fn macro_root_finding(p: &PathUse) -> Option<Finding> {
    let first = p.segs.first()?;
    (first.starts_with('$') && first != "$crate")
        .then(|| finding(p.line, "a path whose crate a macro fills in"))
}

/// What one path reports: `libc`, the network modules, `std::os::unix::net`, and a glob of `std::process` or `Command`
/// under another name.
fn path_findings(p: &PathUse, roots: &BTreeSet<String>) -> Vec<Finding> {
    let mut out: Vec<Finding> = libc_finding(p, roots).into_iter().collect();
    out.extend(macro_root_finding(p));
    for module in NET_MODULES.iter().filter(|m| starts_with(&p.segs, m)) {
        out.push(finding(
            p.line,
            format!("the network API {}", module.join("::")),
        ));
    }
    if starts_with(&p.segs, &["std", "os", "unix", "net"]) {
        out.push(finding(p.line, "std::os::unix::net"));
    }
    // a glob of std::process, or Command under another name
    if starts_with(&p.segs, &["std", "process"]) {
        if p.glob && p.segs.len() == 2 {
            out.push(finding(p.line, "a glob import of std::process"));
        }
        if p.segs.last().map(String::as_str) == Some("Command") && p.alias.is_some() {
            out.push(finding(p.line, "an alias of Command"));
        }
    }
    out
}

/// The index of the `[` of an attribute (`#[` or `#![`) that starts at `k`.
fn attribute_open(t: &[Tok], k: usize) -> Option<usize> {
    if !is_p(t, k, '#') {
        None
    } else if is_p(t, k + 1, '[') {
        Some(k + 1)
    } else if is_p(t, k + 1, '!') && is_p(t, k + 2, '[') {
        Some(k + 2)
    } else {
        None
    }
}

/// Every attribute that is never closed.
fn unclosed_attributes(t: &[Tok]) -> Vec<Finding> {
    (0..t.len())
        .filter(|&k| attribute_open(t, k).is_some_and(|open| close_checked(t, open).is_none()))
        .map(|k| finding(t[k].line, "an attribute that is never closed"))
        .collect()
}

/// What one identifier at `k` reports on its own: a resolver, a run time lookup, inline assembly, `#[link_name]`.
/// Whether the identifier `name` at `k` is the call of an inline assembly macro.
fn is_asm_macro(t: &[Tok], k: usize, name: &str) -> bool {
    matches!(name, "asm" | "global_asm" | "llvm_asm" | "naked_asm") && is_p(t, k + 1, '!')
}

/// Whether the identifier `name` at `k` is a `link_name` attribute: `#[link_name = ..]`, or the same added by
/// `#[cfg_attr(.., link_name = ..)]`.
fn is_link_name(t: &[Tok], k: usize, name: &str) -> bool {
    name == "link_name" && (is_p(t, k.wrapping_sub(1), '[') || is_p(t, k + 1, '='))
}

fn name_findings(t: &[Tok], k: usize, name: &str) -> Vec<Finding> {
    let line = t[k].line;
    let mut out = Vec::new();
    if RESOLVERS.contains(&name) {
        out.push(finding(line, format!("the resolver {name}")));
    }
    if DYNAMIC_LOOKUP.contains(&name) {
        out.push(finding(
            line,
            format!("{name}: a symbol looked up at run time"),
        ));
    }
    if is_asm_macro(t, k, name) {
        out.push(finding(line, format!("{name}!: inline assembly")));
    }
    if is_link_name(t, k, name) {
        out.push(finding(line, "#[link_name]"));
    }
    out
}

/// A string that turns `cfg(test)` on for the build (`cargo:rustc-cfg=test` from a build script, `--cfg test` in flags):
/// every "declared under cfg(test)" allowance assumes it is off in what ships (#1790 2).
fn cfg_test_findings(line: usize, text: &str) -> Vec<Finding> {
    let squeezed: String = text.split_whitespace().collect();
    // the flag is written in parts, so this file does not hold the text it looks for
    ["rustc-cfg=", "--cfg", "--cfg="]
        .iter()
        .any(|p| squeezed.contains(&format!("{p}test")))
        .then(|| finding(line, "a string that turns cfg(test) on for the build"))
        .into_iter()
        .collect()
}

fn token_findings(t: &[Tok]) -> Vec<Finding> {
    t.iter()
        .enumerate()
        .filter_map(|(k, tok)| match &tok.kind {
            Kind::Id(name) => Some(name_findings(t, k, name)),
            Kind::Str(s) => Some(cfg_test_findings(tok.line, s)),
            _ => None,
        })
        .flatten()
        .collect()
}

/// The `extern` blocks of the token stream: for each, the index of its `{` and of its `}`. A block has an ABI string or
/// none (`extern {`, `unsafe extern {`, `extern "C" {`); `extern "C" fn` and `extern crate` are not blocks.
fn extern_blocks(t: &[Tok]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for k in (0..t.len()).filter(|&k| id(t, k) == Some("extern")) {
        let j = if matches!(
            t.get(k + 1),
            Some(Tok {
                kind: Kind::Str(_),
                ..
            })
        ) {
            k + 2
        } else {
            k + 1
        };
        if is_p(t, j, '{') {
            out.push((j, close_of(t, j)));
        }
    }
    out
}

/// A function an `extern` block declares under the name of a dangerous `libc` call, or under a name a macro fills in (the
/// block is built from names the scan cannot read). Not a socket name.
fn extern_declaration(t: &[Tok], k: usize) -> Option<Finding> {
    if id(t, k) != Some("fn") {
        return None;
    }
    let name = if is_p(t, k + 1, '$') {
        format!("${}", id(t, k + 2)?)
    } else {
        id(t, k + 1)?.to_string()
    };
    let kind = dangerous_libc_name(&name)?;
    (kind != SOCKET_NAME).then(|| finding(t[k].line, format!("an extern declaration of {name}")))
}

fn extern_findings(t: &[Tok]) -> Vec<Finding> {
    extern_blocks(t)
        .into_iter()
        .flat_map(|(open, close)| (open..close).filter_map(|k| extern_declaration(t, k)))
        .collect()
}

/// Everything the scan reports about one file (see the module comment).
pub fn findings(src: &str) -> Vec<Finding> {
    let t = tokenize(src);
    let all = paths(&t);
    let roots = libc_roots(&all);
    let mut out: Vec<Finding> = all.iter().flat_map(|p| path_findings(p, &roots)).collect();
    out.extend(unclosed_attributes(&t));
    out.extend(token_findings(&t));
    out.extend(extern_findings(&t));
    out.sort_by(|a, b| (a.line, &a.what).cmp(&(b.line, &b.what)));
    out.dedup();
    out
}

//! The self-test sources of the guards: the ways past the first version of the guards (each must be reported), the
//! `#[path]` and `include!` reaches of a protected file, the sources that must not be reported, and the scanner's
//! handling of source that is not valid Rust.

use super::gap_cases::{GAP_CLEAN, GAP_EVASIONS, missed_libc_evasions};
use super::items::{command_uses, mod_decls, path_decls, path_targets};
use super::lex::tokenize;
use super::paths::paths;
use super::rules::{
    LIBC_NET_CALLS, LIBC_NET_NAMES, LIBC_NET_PREFIXES, LIBC_SPAWN_CALLS, NET_MODULES, RESOLVERS,
    findings,
};

/// The fixed evasions: `(what, source)`, each in a new file with no allowance.
const FIXED_EVASIONS: &[(&str, &str)] = &[
    (
        "a shebang line holding a quote",
        "#!/x\"\nfn f() { unsafe { libc::socket(1, 2, 3) }; }\n",
    ),
    (
        "a shebang with env",
        "#!/usr/bin/env run\nuse libc::connect;\n",
    ),
    (
        "a left-to-right mark before ::",
        "fn f() { unsafe { libc\u{200e}::socket(1, 2, 3) }; }\n",
    ),
    (
        "a right-to-left mark before ::",
        "fn f() { unsafe { libc\u{200f}::connect(1, 2, 3) }; }\n",
    ),
    (
        "a mark after ::",
        "fn f() { unsafe { libc::\u{200e}socket(1, 2, 3) }; }\n",
    ),
    (
        "a mark in a use list",
        "use libc\u{200e}::{socket, connect};\n",
    ),
    (
        "a next-line character before ::",
        "fn f() { unsafe { libc\u{85}::socket(1, 2, 3) }; }\n",
    ),
    (
        "a line separator before ::",
        "fn f() { unsafe { libc\u{2028}::socket(1, 2, 3) }; }\n",
    ),
    (
        "a paragraph separator in a use",
        "use libc\u{2029}::socket;\n",
    ),
    (
        "a mark in a network module path",
        "use nix\u{200e}::sys::socket;\n",
    ),
    (
        "a // inside a string before the call",
        "let _u = \"//\"; unsafe { libc::connect(fd, a, 3) };\n",
    ),
    (
        "a URL string before the call",
        "let u = \"https://example.com\"; let r = libc::socket(2, 1, 0);\n",
    ),
    (
        "a block comment holding // before the call",
        "/* // */ unsafe { libc::connect(1, 2, 3) };\n",
    ),
    (
        "a char literal of a slash then //",
        "let c = '/'; let u = \"//\"; libc::bind(1, 2, 3);\n",
    ),
    (
        "a raw string holding //",
        "let u = r#\"//\"#; libc::listen(1, 2);\n",
    ),
    (
        "syscall with SYS_socket",
        "unsafe { libc::syscall(libc::SYS_socket, 2, 1, 0) };\n",
    ),
    (
        "syscall with a number",
        "unsafe { libc::syscall(41, 2, 1, 0) };\n",
    ),
    ("SYS_connect alone", "let n = libc::SYS_connect;\n"),
    (
        "an alias from use libc as",
        "use libc as l;\nfn f() { unsafe { l::socket(1, 2, 3) }; }\n",
    ),
    (
        "an alias from extern crate",
        "extern crate libc as l;\nfn f() { unsafe { l::connect(1, 2, 3) }; }\n",
    ),
    (
        "an alias from use libc::{self as l}",
        "use libc::{self as l};\nfn f() { unsafe { l::bind(1, 2, 3) }; }\n",
    ),
    (
        "a leading :: path",
        "fn f() { unsafe { ::libc::connect(1, 2, 3) }; }\n",
    ),
    ("a leading :: in a use", "use ::libc::{socket};\n"),
    ("two spaces after use", "use  libc::{socket};\n"),
    (
        "spaces around ::",
        "fn f() { unsafe { libc :: socket(1, 2, 3) }; }\n",
    ),
    (
        "a path split over lines",
        "fn f() { unsafe { libc\n        ::\n        socket(1, 2, 3) }; }\n",
    ),
    (
        "a use list with a trailing comma",
        "use libc::{ socket , };\n",
    ),
    (
        "a nested use list",
        "use libc::{c_int, {connect, pid_t}};\n",
    ),
    ("an import with as", "use libc::socket as mk;\n"),
    ("a glob import", "use libc::*;\n"),
    (
        "extern with no ABI",
        "extern {\n    fn socket(a: i32, b: i32, c: i32) -> i32;\n}\n",
    ),
    (
        "unsafe extern with no ABI",
        "unsafe extern {\n    fn connect(a: i32, b: *const u8, c: u32) -> i32;\n}\n",
    ),
    (
        "extern with two spaces",
        "extern  \"C\"  {\n    fn\tsocket(a: i32) -> i32;\n}\n",
    ),
    (
        "extern with a system ABI",
        "unsafe extern \"system\" {\n    fn bind(a: i32) -> i32;\n}\n",
    ),
    (
        "a link_name",
        "extern \"C\" {\n    #[link_name = \"socket\"]\n    fn mk(a: i32, b: i32, c: i32) -> i32;\n}\n",
    ),
    (
        "Command under another name",
        "use std::process::Command as C;\nfn f() { C::new(\"curl\"); }\n",
    ),
    ("a glob of std::process", "use std::process::*;\n"),
    (
        "Command in a nested use",
        "use std::process::{Child, Command as Run};\n",
    ),
    (
        "libc::execvp",
        "fn f() { unsafe { libc::execvp(a, b) }; }\n",
    ),
    (
        "libc::execve",
        "fn f() { unsafe { libc::execve(a, b, c) }; }\n",
    ),
    ("libc::system", "fn f() { unsafe { libc::system(c) }; }\n"),
    ("libc::popen", "fn f() { unsafe { libc::popen(a, b) }; }\n"),
    (
        "libc::posix_spawnp",
        "fn f() { unsafe { libc::posix_spawnp(a, b, c, d, e, f) }; }\n",
    ),
    ("nix in braces", "use nix::{sys::socket};\n"),
    ("rustix in braces", "use rustix::{net::connect};\n"),
    (
        "nix by path",
        "fn f() { nix::sys::socket::socket(a, b, c, d); }\n",
    ),
    (
        "std::os::unix::net in braces",
        "use std::os::unix::{net};\n",
    ),
    (
        "std::os::unix::net with a type",
        "use std::os::unix::net::{UnixStream};\n",
    ),
    ("tokio in braces", "use tokio::{net::TcpStream};\n"),
    (
        "libc connectx",
        "fn f() { unsafe { libc::connectx(1, 2, 3) }; }\n",
    ),
    (
        "libc sendmsg_x",
        "fn f() { unsafe { libc::sendmsg_x(1, 2, 3) }; }\n",
    ),
    (
        "libc paccept",
        "fn f() { unsafe { libc::paccept(1, 2, 3, 4) }; }\n",
    ),
    ("libc socklen_t", "let n: libc::socklen_t = 0;\n"),
    ("libc INADDR_ANY", "let a = libc::INADDR_ANY;\n"),
    ("libc NETLINK_ROUTE", "let p = libc::NETLINK_ROUTE;\n"),
    (
        "libc getifaddrs",
        "fn f() { unsafe { libc::getifaddrs(p) }; }\n",
    ),
    ("libc res_init", "fn f() { unsafe { libc::res_init() }; }\n"),
    ("libc SIOCGIFADDR", "let r = libc::SIOCGIFADDR;\n"),
    (
        "a macro that fills in the libc name",
        "macro_rules! m { ($f:ident) => { unsafe { libc::$f(1, 2, 3) } }; }\n",
    ),
    (
        "inline assembly",
        "fn f() { unsafe { std::arch::asm!(\"syscall\"); } }\n",
    ),
    (
        "dlsym",
        "fn f() { let p = unsafe { libc::dlsym(h, name) }; }\n",
    ),
    (
        "dlopen",
        "fn f() { let h = unsafe { libc::dlopen(p, 1) }; }\n",
    ),
];

/// The evasions generated from the pattern lists: every call, name, prefix, module and resolver they hold.
fn list_evasions() -> Vec<(&'static str, String)> {
    let mut v: Vec<(&'static str, String)> = Vec::new();
    for call in LIBC_NET_CALLS {
        v.push((
            "every libc call by path",
            format!("fn f() {{ unsafe {{ libc::{call}(1, 2, 3) }}; }}\n"),
        ));
        v.push((
            "every libc call by import",
            format!("use libc::{{c_int, {call}}};\n"),
        ));
        v.push((
            "every libc call by import over lines",
            format!("use libc::{{\n    c_int,\n    {call} as raw,\n}};\n"),
        ));
        v.push((
            "every libc call by extern declaration",
            format!("unsafe extern \"C\" {{\n    fn {call}(a: i32) -> i32;\n}}\n"),
        ));
    }
    for call in LIBC_SPAWN_CALLS {
        v.push((
            "every libc spawn call by path",
            format!("fn f() {{ unsafe {{ libc::{call}(1, 2, 3) }}; }}\n"),
        ));
        v.push((
            "every libc spawn call by import",
            format!("use libc::{call};\n"),
        ));
    }
    for p in LIBC_NET_PREFIXES {
        v.push((
            "every libc socket prefix",
            format!("let x = libc::{p}FOO;\n"),
        ));
    }
    for n in LIBC_NET_NAMES {
        v.push(("every libc socket name", format!("let x: libc::{n} = 0;\n")));
    }
    for m in NET_MODULES {
        v.push((
            "every network module",
            format!("fn f() {{ {}::thing(); }}\n", m.join("::")),
        ));
        v.push((
            "every network module in a use",
            format!("use {}::thing;\n", m.join("::")),
        ));
    }
    for r in RESOLVERS {
        v.push(("every resolver", format!("fn f() {{ x.{r}(); }}\n")));
    }
    v
}

/// One throwaway source per way past the first version of the guards (#1783): `(what, file, source)`. The guards must
/// report each of them in a file that has no allowance. `file` is where the source pretends to live (a `#[path]` is
/// read against it).
pub fn evasions() -> Vec<(&'static str, &'static str, String)> {
    let new = "src/some/new_file.rs";
    let fixed = FIXED_EVASIONS
        .iter()
        .map(|(what, src)| (*what, src.to_string()));
    let gaps = GAP_EVASIONS
        .iter()
        .map(|(what, src)| (*what, src.to_string()));
    fixed
        .chain(gaps)
        .chain(missed_libc_evasions())
        .chain(list_evasions())
        .map(|(what, src)| (what, new, src))
        .collect()
}

/// Throwaway sources that pull the protected file `target` (a path relative to the crate, like `src/a/tests.rs`) into
/// another file with `#[path]` or `include!`: from its own directory, and from a sibling directory with `..`.
pub fn path_evasions(target: &str) -> Vec<(&'static str, String, String)> {
    let (dir, name) = target.rsplit_once('/').unwrap();
    let root = target.split('/').next().unwrap();
    let below = &target[root.len() + 1..];
    vec![
        (
            "a #[path] to a protected file from its own directory",
            format!("{dir}/zz_includer.rs"),
            format!("#[path = \"{name}\"]\nmod shipped_copy;\n"),
        ),
        (
            "a #[path] with .. to a protected file",
            format!("{root}/zz_other/zz_includer.rs"),
            format!("#[path = \"../{below}\"] mod shipped_copy;\n"),
        ),
        (
            "an include! of a protected file",
            format!("{dir}/zz_includer.rs"),
            format!("include!(\"{name}\");\n"),
        ),
        (
            "a #[path] added by cfg_attr to a protected file",
            format!("{dir}/zz_includer.rs"),
            format!("#[cfg_attr(all(), path = \"{name}\")]\nmod shipped_copy;\n"),
        ),
    ]
}

/// The sources the guards must not report: `(what, source)`.
const CLEAN_SOURCES: &[(&str, &str)] = &[
    (
        "a comment",
        "// libc::socket(a, b, c) is what the guard looks for\nfn f() {}\n",
    ),
    ("a doc comment", "/// says libc::connect\nfn f() {}\n"),
    ("a block comment", "/* libc::bind(1, 2, 3) */ fn f() {}\n"),
    (
        "a nested block comment",
        "/* a /* libc::listen(1, 2) */ b */ fn f() {}\n",
    ),
    (
        "a string",
        "fn f() { let s = \"libc::socket(1, 2, 3)\"; }\n",
    ),
    (
        "a raw string",
        "fn f() { let s = r#\"use libc::*; libc::connect\"#; }\n",
    ),
    (
        "a URL",
        "fn f() { let u = \"https://example.com/path\"; }\n",
    ),
    ("mkfifo", "fn f() { unsafe { libc::mkfifo(p, 0o600) }; }\n"),
    ("tcgetsid", "fn f() { unsafe { libc::tcgetsid(fd) }; }\n"),
    ("plain libc imports", "use libc::{c_int, pid_t};\n"),
    (
        "an alias used for a plain call",
        "use libc as l;\nfn f() { unsafe { l::mkfifo(p, 0o600) }; }\n",
    ),
    (
        "an extern callback",
        "extern \"C\" fn restore(sig: libc::c_int) {}\n",
    ),
    (
        "an extern block of other functions",
        "unsafe extern \"C\" {\n    fn getpid() -> i32;\n}\n",
    ),
    (
        "names that only look alike",
        "fn socket_path() {}\nfn connect_timeout() {}\nlet bind_address = 1;\n",
    ),
    (
        "std::net addresses",
        "use std::net::{IpAddr, SocketAddr};\n",
    ),
    (
        "Command with its own name",
        "use std::process::{Child, Command, Stdio};\n",
    ),
    ("a constant of a plain type", "let m = libc::c_int::MAX;\n"),
];

/// Sources the guards must not report: the same words as strings and comments, and libc names that make no network use.
pub fn clean_sources() -> Vec<(&'static str, String)> {
    CLEAN_SOURCES
        .iter()
        .chain(GAP_CLEAN)
        .map(|(what, src)| (*what, src.to_string()))
        .collect()
}

/// Source that is not valid Rust must not panic the scanner: an attribute that is never closed is a finding, and nothing
/// that follows can slice out of bounds.
pub fn check_unclosed_attributes() {
    for src in [
        "#[",
        "#[cfg(test",
        "mod a; #[cfg(test",
        "#![",
        "mod a;\n#[path = \"x.rs\"",
        "#[a] #[b",
        "#[cfg(test)] mod t; #[",
    ] {
        let _ = tokenize(src);
        let _ = mod_decls(src);
        let _ = path_decls(src);
        let _ = path_targets(src);
        let _ = command_uses(src);
        let _ = paths(&tokenize(src));
        let f = findings(src);
        assert!(
            f.iter().any(|x| x.what.contains("never closed")),
            "no finding for {src:?}: {f:?}"
        );
    }
    // a closed attribute is no finding
    assert!(
        findings("#[cfg(test)] mod t;")
            .iter()
            .all(|x| !x.what.contains("never closed"))
    );
}

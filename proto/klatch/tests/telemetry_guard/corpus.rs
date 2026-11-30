//! The planted sources the scans must flag, and the planted dependency trees, documents, installer lines and manifests
//! the other checks must refuse. Each list says what a check catches; a check that stops catching one fails its test.

/// The `libc` calls each planted four ways by `flagged_snippets`.
const LIBC_CALLS: &[&str] = &[
    "socket",
    "socketpair",
    "connect",
    "bind",
    "listen",
    "accept",
    "accept4",
    "sendto",
    "sendmsg",
    "sendmmsg",
    "recvfrom",
    "recvmsg",
    "recvmmsg",
    "send",
    "recv",
    "getaddrinfo",
    "getnameinfo",
    "gethostbyname",
    "gethostbyaddr",
    "getsockname",
    "getpeername",
    "setsockopt",
    "getsockopt",
    "shutdown",
];

/// `libc` socket constants and types, each planted alone.
const LIBC_SOCKET_NAMES: &[&str] = &[
    "libc::AF_INET",
    "libc::AF_INET6",
    "libc::AF_UNIX",
    "libc::AF_NETLINK",
    "libc::SOCK_STREAM",
    "libc::SOCK_DGRAM",
    "libc::IPPROTO_TCP",
    "libc::SOL_SOCKET",
    "libc::sockaddr_in",
    "libc::sockaddr_un",
    "libc::addrinfo",
    "libc::msghdr",
];

/// Other network crates and `std` names, each planted alone.
const OTHER_NETWORK_NAMES: &[&str] = &[
    "nix::sys::socket::socket(a, b, c, d)",
    "rustix::net::socket(a, b, c)",
    "socket2::Socket::new(a, b, c)",
    "tokio::net::TcpStream::connect(a)",
    "mio::net::TcpListener::bind(a)",
    "async_std::net::UdpSocket::bind(a)",
    "smol::net::TcpStream::connect(a)",
    "std::os::unix::net::UnixDatagram::unbound()",
    "std::os::unix::net::UnixListener::bind(a)",
    "std::net::TcpStream::connect(a)",
    "std::net::UdpSocket::bind(a)",
    "std::net::TcpListener::bind(a)",
    "addr.to_socket_addrs()",
    "std::net::ToSocketAddrs::to_socket_addrs(&a)",
    "tokio::net::lookup_host(a)",
    "TcpSocket::new_v4()",
    "UnixSeqpacket::connect(a)",
];

/// The four ways a `libc` call is planted: by path, by import, by import over lines, by extern declaration.
fn libc_call_snippets(call: &str) -> [(&'static str, String); 4] {
    [
        (
            "a libc call by path",
            format!("    let r = unsafe {{ libc::{call}(fd, std::ptr::null_mut(), 0) }};\n"),
        ),
        (
            "a libc call by import",
            format!("use libc::{{c_int, {call}}};\nfn f() {{ unsafe {{ {call}(1, 2, 3) }}; }}\n"),
        ),
        (
            "a libc call by import over lines",
            format!("use libc::{{\n    c_int,\n    {call} as raw_call,\n}};\n"),
        ),
        (
            "an extern declaration",
            format!("unsafe extern \"C\" {{\n    fn {call}(a: i32, b: i32, c: i32) -> i32;\n}}\n"),
        ),
    ]
}

/// A throwaway source line per pattern that the guard must flag, with the pattern's name for the message.
pub fn flagged_snippets() -> Vec<(&'static str, String)> {
    let mut v: Vec<(&'static str, String)> = LIBC_CALLS
        .iter()
        .flat_map(|c| libc_call_snippets(c))
        .collect();
    v.extend(LIBC_SOCKET_NAMES.iter().map(|what| {
        (
            "a libc socket constant or type",
            format!("    let x = {what};\n"),
        )
    }));
    v.push(("a glob import of libc", "use libc::*;\n".to_string()));
    v.push((
        "a glob import of libc in braces",
        "use libc::{c_int, *};\n".to_string(),
    ));
    v.extend(OTHER_NETWORK_NAMES.iter().map(|what| {
        (
            "another network crate or std name",
            format!("    let c = {what};\n"),
        )
    }));
    v
}

/// Ways to start a program that is not `Command::new("literal")` called at once, or a program a new file may not start.
pub const PLANTED_PROGRAM_STARTS: &[(&str, &str)] = &[
    (
        "a type alias",
        "type C = std::process::Command;\nfn f() { C::new(\"curl\"); }\n",
    ),
    (
        "map with Command::new",
        "use std::process::Command;\nfn f() { v.iter().map(Command::new); }\n",
    ),
    ("a UFCS call", "fn f() { <Command>::new(\"curl\"); }\n"),
    (
        "a path value",
        "fn f() { let mk = Command::new; mk(\"curl\"); }\n",
    ),
    (
        "a nested use with map",
        "use std::process::{Stdio, Command};\nfn f() { v.map(Command::new); }\n",
    ),
    (
        "sh -c in a file that may not run sh",
        "fn f() { Command::new(\"sh\").arg(\"-c\"); }\n",
    ),
    (
        "a mark before ::",
        "fn f() { Command\u{200e}::new(\"curl\"); }\n",
    ),
    (
        "a mark after ::",
        "fn f() { Command::\u{200f}new(\"curl\"); }\n",
    ),
    (
        "a line separator in the call",
        "fn f() { Command\u{2028}::new(\"curl\"); }\n",
    ),
    (
        "a shebang line holding a quote",
        "#!/x\"\nfn f() { Command::new(\"curl\"); }\n",
    ),
    (
        "a program with spaces around the path",
        "fn f() { Command :: new ( \"curl\" ); }\n",
    ),
];

/// `#[path]` and `include!` targets that are not Rust or not there: `(what, file, source)`.
pub const PLANTED_PATH_TARGETS: &[(&str, &str, &str)] = &[
    (
        "a non-Rust target",
        "src/some/new_file.rs",
        "#[path = \"sock.inc\"]\nmod sock;\n",
    ),
    (
        "a non-Rust target that exists",
        "src/some/new_file.rs",
        "#[path = \"../../Cargo.toml\"]\nmod sock;\n",
    ),
    (
        "a non-Rust target with a dot dot",
        "src/a/b.rs",
        "#[path = \"../c/sock.txt\"] mod sock;\n",
    ),
    (
        "an include! of a non-Rust file",
        "src/some/new_file.rs",
        "include!(\"sock.inc\");\n",
    ),
    (
        "a missing Rust target",
        "src/some/new_file.rs",
        "#[path = \"nowhere.rs\"]\nmod nowhere;\n",
    ),
    (
        "a missing Rust target through ..",
        "src/some/new_file.rs",
        "#[path = \"../nowhere/x.rs\"]\nmod nowhere;\n",
    ),
];

/// The same socket items out of `std::net`, written every way (each must be found), and uses that are not one.
pub const STD_NET_SOCKET_SOURCES: &[&str] = &[
    "use std::net::TcpStream;",
    "use std::net::{IpAddr, TcpStream};",
    "use std::net::{self, UdpSocket};",
    "use std::{net::TcpListener};",
    "fn f() { std::net::UdpSocket::bind(a); }",
    "fn f() { let s = std :: net :: TcpStream :: connect(a); }",
    "use std::net::ToSocketAddrs;",
    "fn f() { std::net::lookup_host(a); }",
];

pub const STD_NET_ADDRESS_SOURCES: &[&str] = &[
    "use std::net::{IpAddr, SocketAddr};",
    "use std::net::Shutdown;",
    "let s = \"std::net::TcpStream\";",
];

/// Network calls that stay a problem in a file with an allowance.
pub const CALLS_IN_AN_ALLOWED_FILE: &[&str] = &[
    "fn f() { unsafe { libc::connect(fd, a, 3) }; }",
    "fn f() { unsafe { libc::socket(libc::AF_INET, libc::SOCK_STREAM, 0) }; }",
    "fn f() { unsafe { libc::socketpair(1, 2, 3, p) }; }",
    "fn f() { unsafe { libc::syscall(41) }; }",
];

/// Document lines that fetch a script and pipe it into a shell (each must be found), and lines that do not.
pub const PIPED_DOWNLOADS: &[&str] = &[
    "curl -fsSL https://example.com/install.sh | sh",
    "curl https://example.com/x |bash",
    "wget -qO- https://example.com/x | bash",
    "wget -qO- https://example.com/x |sh",
];

pub const NOT_PIPED_DOWNLOADS: &[&str] = &[
    "curl -fsSLO https://github.com/hslee16/klatch/releases/download/v1/klatch.tar.gz",
    "cat install.sh | sh",
    "sh install.sh",
];

/// Installer urls that are not GitHub over https (each must be refused), and urls that are.
pub const BAD_INSTALLER_URLS: &[&str] = &[
    "curl -fsSL https://example.com/klatch.tar.gz",
    "curl -fsSL \"https://github.com.example.net/x\"",
    "curl -fsSL http://github.com/hslee16/klatch",
    "curl -fsSL http://api.github.com/repos",
    // #1847: a url inside a `${VAR:-default}`, which the word split never judged
    "BASE=\"${KLATCH_INSTALL_BASE_URL:-https://github.com.evil.example/$REPO/releases/download}\"",
    "BASE=\"${KLATCH_INSTALL_BASE_URL:-https://github.com@evil.example/$REPO/releases/download}\"",
    "BASE=\"${KLATCH_INSTALL_BASE_URL:-http://github.com/$REPO/releases/download}\"",
    "BASE=\"${KLATCH_INSTALL_BASE_URL:-https://evil.example}\"",
    // #1847: a host chosen at run time, an uppercase scheme, a scheme that is not https, a url without its two slashes
    "curl -fsSL \"https://$HOST/x\"",
    "curl -fsSL \"https://${HOST}/x\"",
    "curl -fsSL HTTPS://evil.example/x",
    "curl -fsSL HTTPS://github.com/x",
    "curl -fsSL Https://github.com.evil.example/x",
    "fetch_stdout \"ftp://github.com/x\"",
    "fetch_stdout \"$S://github.com/x\"",
    "curl -fsSL ://evil.example/x",
    "curl -fsSL https:evil.example/x",
    "curl -fsSL HTTP:/evil.example/x",
    // #1848 M7: a host that only ends in github.com, and every other way a host is close to GitHub's but is not it
    "curl -fsSL https://evilgithub.com/x",
    "curl -fsSL https://api.github.com.evil.example/x",
    "curl -fsSL https://github.com./x",
    "curl -fsSL https://GITHUB.COM.evil.example/x",
    "curl -fsSL https://github.com:8443/x",
    "curl -fsSL https://user@github.com/x",
    "curl -fsSL https://github.com%2eevil.example/x",
    "curl -fsSL https://github.com\\@evil.example/x",
    // the shell joins what follows a closing quote, and a line that ends in a backslash, onto the url
    "curl -fsSL \"https://github.com\"evil.example/x",
    "curl -fsSL \"https://github.com\"'.evil.example/x'",
    "curl -fsSL https://github.com\\\n.evil.example/x",
    "curl -fsSL \"${A:-https://github.com}\"evil.example",
    "curl -fsSL https://github.com\u{a0}.evil.example/x",
    "curl -fsSL https://github.com?per_page=1",
];

pub const GOOD_INSTALLER_URLS: &[&str] = &[
    "curl -fsSL https://github.com/hslee16/klatch/releases/download/v1/x.tar.gz",
    "curl -fsSL \"https://api.github.com/repos/hslee16/klatch/releases/latest\"",
    "BASE=\"${KLATCH_INSTALL_BASE_URL:-https://github.com/$REPO/releases/download}\"",
    "#   curl -fsSLO https://github.com/hslee16/klatch/releases/download/<tag>/install.sh   # download it,",
    "tag=$(fetch_stdout \"https://api.github.com/repos/$REPO/releases?per_page=1\" | head -n 1)",
    "curl -fsSL 'https://github.com/x' $(echo https://api.github.com)",
    "fetch \"https://github.com\" \"${B:-https://api.github.com}\"",
    "DEST=\"${FILE:-$HOME}\" X=\"$HTTP:y\"",
];

/// The names the ticket says the pattern lists must keep: dropping one from a list fails its test.
pub const MUST_CATCH_CALLS: &[&str] = &[
    "socket",
    "socketpair",
    "connect",
    "connectx",
    "bind",
    "listen",
    "accept",
    "paccept",
    "sendto",
    "sendmsg",
    "sendmsg_x",
    "recvfrom",
    "recvmsg",
    "getaddrinfo",
    "getifaddrs",
    "res_init",
    "syscall",
];

pub const MUST_CATCH_SPAWNS: &[&str] = &["execvp", "system", "popen", "posix_spawnp", "fexecve"];

pub const MUST_CATCH_PREFIXES: &[&str] = &[
    "AF_", "SOCK_", "IPPROTO_", "sockaddr", "SYS_", "INADDR_", "NETLINK_", "SIOC", "SO_", "MSG_",
    "PF_",
];

pub const MUST_CATCH_RESOLVERS: &[&str] = &[
    "ToSocketAddrs",
    "lookup_host",
    "getaddrinfo",
    "to_socket_addrs",
    "getnameinfo",
];

pub const MUST_CATCH_SOCKETS: &[&str] = &[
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

/// Every crate `NETWORK` must keep, written out so dropping a name from the list fails a test (#1848 M25: the planted tree
/// test looped over `NETWORK` itself, so a name dropped from it was never planted).
pub const MUST_CATCH_CRATES: &[&str] = &[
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

/// The directories whose Rust files must tokenize with balanced brackets, relative to this crate.
pub const TOKENIZED_DIRS: &[&str] = &[
    "../klatch/src",
    "../klatch/tests",
    "../klatch/fuzz",
    "../klatch-server/src",
    "../klatch-server/tests",
    "../klatch-bench/src",
    "../wire",
    "../linux-keys",
    "../linux-discovery",
];

/// Files that are not the file of an allowance, though their names are close to one.
pub const NOT_THE_ALLOWED_FILE: &[&str] = &[
    "src/harness/hooks_pointer.rs",
    "src/harness/other/tests.rs",
    "src/x/src/harness/hooks_pointer/tests.rs",
    "tests/other.rs",
    "src/tests/harness_peer_identity.rs",
];

/// Network uses planted in `build.rs`, a test crate and a fuzz target: each is judged as in `src`.
pub const PLANTED_OUTSIDE_SRC: &[(&str, &str)] = &[
    (
        "a TcpStream connect",
        "fn f() { std::net::TcpStream::connect(\"example.com:80\"); }\n",
    ),
    (
        "a UdpSocket bind",
        "use std::net::UdpSocket;\nfn f() { UdpSocket::bind(a); }\n",
    ),
    (
        "a libc connect",
        "fn f() { unsafe { libc::connect(1, 2, 3) }; }\n",
    ),
];

/// A manifest whose features keep every client connect and the Jev HTTP client out of the default build.
pub const OK_MANIFEST: &str = "[features]\ndefault = [\"cli\"]\ncli = [\"client\"]\nclient = []\nclient-socket = [\"client\"]\nclient-http = [\"client\"]\njev-http = [\"client\", \"dep:ureq\"]\n";

/// Ways a default build turns on `{F}` through another feature (#1848): each replaces the line of `OK_MANIFEST` that sets
/// the feature it starts with. The old check read only the bodies of `default`, `client` and `cli`.
pub const TURNED_ON_THROUGH_ANOTHER_FEATURE: &[&str] = &[
    "default = [\"cli\", \"full\"]\nfull = [\"{F}\"]",
    "default = [\"cli\", \"a\"]\na = [\"b\"]\nb = [\"{F}\"]",
    "cli = [\"client\", \"full\"]\nfull = [\"{F}\"]",
    "client = [\"full\"]\nfull = [\"{F}\"]",
    "default = [\"cli\", \"full\"]\n\"full\" = [\"{F}\"]",
    "default = ['cli', 'full']\nfull = ['{F}']",
    "default = [\n    \"cli\",\n    \"full\",\n]\nfull = [\n    \"{F}\",\n]",
    "default = [\"cli\", \"a\"]\na = [\"b\"]\nb = [\"a\", \"{F}\"]",
    // #1869 F2: deeper than the three features a capped walk would follow; F11: through hyphenated names
    "default = [\"cli\", \"a\"]\na = [\"b\"]\nb = [\"c\"]\nc = [\"d\"]\nd = [\"e\"]\ne = [\"{F}\"]",
    "default = [\"cli\", \"full-set\"]\nfull-set = [\"more-of-it\"]\nmore-of-it = [\"{F}\"]",
];

/// `OK_MANIFEST` with the line that sets the first feature of `template` replaced by `template`, `{F}` being `feature`.
pub fn planted_manifest(template: &str, feature: &str) -> String {
    let key = template.split('=').next().unwrap().trim();
    let line = OK_MANIFEST
        .lines()
        .find(|l| l.starts_with(&format!("{key} =")))
        .unwrap_or_else(|| panic!("OK_MANIFEST sets no feature {key}"));
    OK_MANIFEST.replace(line, &template.replace("{F}", feature))
}

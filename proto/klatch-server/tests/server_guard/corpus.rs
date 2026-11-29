//! The planted sources the tests of `no_network.rs` feed the scans: each one must be flagged (or, for the clean ones, must
//! not be), and each bind count must come out exact. Not a test file; the sources are string literals, so the guard's own
//! scan of `tests/` does not read them as code.

/// Networking crates that may not be in klatch-server's dependency tree.
pub const NETWORK_CRATES: &[&str] = &[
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
    "nix",
    "rustix",
    "tiny_http",
    "axum",
    "warp",
    "actix-web",
    // tungstenite itself is allowed since #112, as its frame layer only: see the test that holds it to that
    "tokio-tungstenite",
    "tokio",
    "async-std",
    "smol",
    "mio",
    "socket2",
    "native-tls",
    "openssl",
    "quinn",
    "hickory-resolver",
    "trust-dns-resolver",
];

/// TLS stacks, crypto libraries and certificate tools that may not be linked into klatch-server.
pub const OTHER_TLS_CRATES: &[&str] = &[
    "native-tls",
    "openssl",
    "aws-lc-rs",
    "aws-lc-sys",
    "boring",
    "rcgen",
    "x509-parser",
    "rustls-native-certs",
    "webpki-roots",
];

/// What `src/tls.rs` must contain: the one verifier is rustls's own, built on the operator's CA file, client
/// authentication is its default (a required certificate), and the CRL option (#1491) goes through that same verifier,
/// with expiry enforced.
pub const TLS_MUST_CONTAIN: &[&str] = &[
    "WebPkiClientVerifier::builder_with_provider(",
    "with_client_cert_verifier(",
    "check_peer(Security::MutualTls",
    ".with_crls(",
    ".enforce_revocation_expiration()",
];

/// Every spelling of a connect or a bind, through the loopback aliases and any spacing (#1783): (what, file, source).
pub const TOKEN_SPELLINGS: &[(&str, &str, &str)] = &[
    (
        "the Stream alias from another file",
        "src/wire_http.rs",
        "fn f() { crate::loopback::Stream::connect(\"evil:443\"); }\n",
    ),
    (
        "the Listener alias from another file",
        "src/wire_http.rs",
        "fn f() { crate::loopback::Listener::bind(\"0.0.0.0:80\"); }\n",
    ),
    (
        "spaces around ::",
        "src/loopback.rs",
        "fn f() { TcpStream :: connect(a); }\n",
    ),
    (
        "UFCS connect",
        "src/loopback.rs",
        "fn f() { <TcpStream>::connect(a); }\n",
    ),
    (
        "a split path",
        "src/wire_http.rs",
        "fn f() { TcpStream\n    ::\n    connect(a); }\n",
    ),
    (
        "connect_timeout",
        "src/wire_http.rs",
        "fn f() { TcpStream::connect_timeout(&a, t); }\n",
    ),
    (
        "a bind from another file",
        "src/wire_http.rs",
        "fn f() { TcpListener :: bind(a); }\n",
    ),
    (
        "a UFCS bind from another file",
        "src/daemon.rs",
        "fn f() { <TcpListener>::bind(a); }\n",
    ),
    (
        "a Unix connect outside the daemon",
        "src/wire_http.rs",
        "fn f() { UnixStream :: connect(p); }\n",
    ),
];

/// Sources and the number of binds read from their tokens: every spelling counts, a comment or a string does not.
pub const SPELLED_BIND_COUNTS: &[(&str, usize)] = &[
    (
        "TcpListener :: bind(a); <TcpListener>::bind(b); Listener::bind(c); loopback::Listener\n::\nbind(d);",
        4,
    ),
    ("// TcpListener::bind(a)\nlet s = \"TcpListener::bind\";", 0),
];

/// Every way to start a program (#1783): (what, source).
pub const PROGRAM_STARTS: &[(&str, &str)] = &[
    (
        "a call",
        "fn f() { std::process::Command::new(\"curl\"); }\n",
    ),
    ("a type alias", "type C = std::process::Command;\n"),
    (
        "map with Command::new",
        "use std::process::{Stdio, Command};\nfn f() { v.map(Command::new); }\n",
    ),
    ("a UFCS call", "fn f() { <Command>::new(\"curl\"); }\n"),
    ("a path value", "fn f() { let mk = Command::new; }\n"),
    ("only an import", "use std::process::{Stdio, Command};\n"),
];

/// A second declaration of the daemon's tests, appended to the real `src/daemon.rs`: (what, extra text).
pub const SECOND_DECLARATIONS: &[(&str, &str)] = &[
    (
        "a second unconditional declaration",
        "\n#[path = \"daemon_tests.rs\"]\nmod shipped;\n",
    ),
    (
        "a second conditional declaration",
        "\n#[cfg(test)]\n#[path = \"daemon_tests.rs\"]\nmod shipped;\n",
    ),
];

/// A `#[path]` or `include!` of a target that is not Rust or does not exist (#1783): (what, file, source).
pub const BAD_PATH_TARGETS: &[(&str, &str, &str)] = &[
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
        "an include! of a non-Rust file",
        "src/some/new_file.rs",
        "include!(\"sock.inc\");\n",
    ),
    (
        "a missing Rust target",
        "src/some/new_file.rs",
        "#[path = \"nowhere.rs\"]\nmod nowhere;\n",
    ),
];

/// Sources and the modules of `ring` that `ring_paths` reads from them past a tricky literal (#1783).
pub const RING_PATH_CASES: &[(&str, &[&str])] = &[
    (
        "let q = '\\''; let d = \"\"; ring::digest::SHA1;",
        &["digest"],
    ),
    ("quotes! { '\\'', '\"' } ring::hmac::Key;", &["hmac"]),
    (
        "let _a = cr\"\\\"; let _b = c\"\"; ring::rand::SystemRandom;",
        &["rand"],
    ),
];

/// A connect or a bind through any name the file gives a socket type (#1783): (what, file, source).
pub const ALIAS_SPELLINGS: &[(&str, &str, &str)] = &[
    (
        "a use rename of the Stream alias",
        "src/wire_http.rs",
        "use crate::loopback::Stream as S;\nfn f() { S::connect(\"evil:443\"); }\n",
    ),
    (
        "a type alias of the Listener alias",
        "src/wire_http.rs",
        "type L = crate::loopback::Listener;\nfn f() { L::bind(\"0.0.0.0:80\"); }\n",
    ),
    (
        "an alias of an alias",
        "src/wire_http.rs",
        "use crate::loopback::Stream as S;\ntype T = S;\nfn f() { T::connect(a); }\n",
    ),
    (
        "a use rename of a use rename",
        "src/wire_http.rs",
        "use crate::loopback::Stream as S;\nuse self::S as T;\nfn f() { T::connect(a); }\n",
    ),
    (
        "a type alias of TcpStream",
        "src/wire_http.rs",
        "type C = std::net::TcpStream;\nfn f() { C::connect(a); }\n",
    ),
    (
        "a use rename of TcpListener",
        "src/wire_http.rs",
        "use std::net::TcpListener as T;\nfn f() { T::bind(a); }\n",
    ),
    (
        "a use rename inside braces",
        "src/wire_http.rs",
        "use std::net::{TcpStream as C, IpAddr};\nfn f() { C::connect(a); }\n",
    ),
    (
        "a Unix alias",
        "src/wire_http.rs",
        "use std::os::unix::net::UnixStream as U;\nfn f() { U::connect(p); }\n",
    ),
    (
        "a UFCS call through an alias",
        "src/wire_http.rs",
        "type L = crate::loopback::Listener;\nfn f() { <L>::bind(a); }\n",
    ),
];

/// Sources with alias names and the number of binds read from their tokens.
pub const ALIASED_BIND_COUNTS: &[(&str, usize)] = &[
    (
        "type L = Listener; fn f() { L::bind(a); Listener::bind(b); }",
        2,
    ),
    (
        "use std::net::TcpListener as T; type U = T; fn f() { U::bind(a); }",
        1,
    ),
];

/// An invisible mark that rustc reads as white space, between path segments (#1783): (what, source).
pub const WHITESPACE_MARKS: &[(&str, &str)] = &[
    (
        "a mark before ::",
        "fn f() { Stream\u{200e}::connect(\"evil:443\"); }\n",
    ),
    (
        "a mark after ::",
        "fn f() { Stream::\u{200f}connect(\"evil:443\"); }\n",
    ),
    (
        "a bind",
        "fn f() { Listener\u{200e}::bind(\"0.0.0.0:80\"); }\n",
    ),
    ("a Command", "fn f() { Command\u{200e}::new(\"curl\"); }\n"),
    (
        "a next-line character",
        "fn f() { TcpStream\u{85}::connect(a); }\n",
    ),
    (
        "a shebang line holding a quote",
        "#!/x\"\nfn f() { TcpStream::connect(a); }\n",
    ),
];

/// One planted line per name that is never allowed, in any file (#1840): (name, line).
pub const NEVER_LINES: &[(&str, &str)] = &[
    ("UdpSocket", "let s = UdpSocket::bind(a);"),
    ("UnixDatagram", "let d = UnixDatagram::unbound();"),
    ("ToSocketAddrs", "fn f<A: ToSocketAddrs>(a: A) {}"),
    ("ureq", "let r = ureq::get(u);"),
    ("reqwest", "let r = reqwest::get(u);"),
    ("hyper", "let c = hyper::Client::new();"),
    ("UNSPECIFIED", "let a = Ipv4Addr::UNSPECIFIED;"),
];

/// One planted line per name only the daemon module may use (#1840): (name, line).
pub const DAEMON_NAME_LINES: &[(&str, &str)] = &[
    ("UnixListener", "let l = UnixListener::bind(p);"),
    ("UnixStream", "let s = UnixStream::pair();"),
    ("std::os::unix::net", "use std::os::unix::net;"),
    ("getsockopt", "unsafe { libc::getsockopt(fd, 1, 2, p, n) };"),
    ("getpeereid", "unsafe { libc::getpeereid(fd, u, g) };"),
    ("SO_PEERCRED", "let o = libc::SO_PEERCRED;"),
    ("LOCAL_PEERPID", "let o = libc::LOCAL_PEERPID;"),
];

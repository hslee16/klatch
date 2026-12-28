//! `klatch-server` starts no program and makes no outbound connection. Since phase 2 (#1058) it may listen on TCP, but
//! only in `src/loopback.rs`, which refuses every address but 127.0.0.1 and ::1, with one narrow exception (#108): the
//! mutual TLS listener (`klatch-server https`) may bind another address when the operator allows it, through
//! `bind_mutual_tls`, which asks `klatch::session::policy::check_mutual_tls_bind` first (a client CA is required and an
//! address off loopback needs `--allow-off-loopback`). TLS is rustls (with ring), named only in `src/tls.rs` and `src/tls_bridge.rs`, and no
//! call that skips a check is named anywhere. Since #102 it may also listen on a Unix
//! domain socket and ask the kernel who is on the other end, but only in `src/daemon.rs`. This is an audit by inspection, like the one for
//! the `klatch` binary (klatch/tests/no_telemetry.rs): it checks what the crate could do (its dependencies and its
//! source), not what one run did. The rules: socket types and `std::net` only in the loopback module (and its tests, for
//! a client connecting to their own listener); no `TcpStream::connect` anywhere else; exactly one `TcpListener::bind`,
//! after the loopback check; the Unix socket types and the peer-credential calls only in the daemon module, which has
//! one `UnixListener::bind` and one `UnixStream::connect` (the probe of its own socket path that tells a live daemon from
//! a dead one's file); no UDP, datagram socket, name resolution or HTTP client anywhere; no `Command`.
//!
//! A tripwire, not a proof (#1787): the scans read source text with a tokenizer (`tests/net_scan`), so they stop the
//! obvious and the cheap evasions, and they cannot see what macros build from names, `crate::` or re-exported paths,
//! `cfg_attr`, `include!(concat!(..))`, a build script that emits `cargo:rustc-cfg=test`, or symbols resolved at run time.
//! The real boundary is the dependency-tree tests (no networking crate in the tree or in `Cargo.lock`), the exact-line
//! allowlists with their reasons, and review. `net_scan/mod.rs` says the same at more length.
//!
//! The rules, the allowances and the planted sources are in `tests/server_guard/`; this file holds the tests.

mod scan_common;
mod server_guard;

use scan_common::*;
use server_guard::allowed::{
    NET_ALLOWED, declared_under_cfg_test, net_problems, protected_test_files,
};
use server_guard::checks::{
    UNLISTED_CALLS, assert_allowance_is_exact, assert_bind_counts, assert_in_order,
    assert_planted_judgments, assert_token_flagged, assert_token_flagged_in, bind_count, callers,
    present, server_dependents, source, temp_crate,
};
use server_guard::corpus;
use server_guard::{
    DAEMON_ONLY, count_in_shipped_code, daemon_problems, file_problems, function, line_problems,
    tls_problems, token_problems,
};
use std::path::Path;

#[test]
fn the_source_opens_no_socket_outside_the_loopback_module_and_starts_no_program() {
    let sources = rust_sources();
    assert!(!sources.is_empty());
    let problems: Vec<String> = sources
        .iter()
        .flat_map(|(rel, text)| file_problems(rel, text))
        .collect();
    assert!(
        problems.is_empty(),
        "outbound capability in the source:\n{}",
        problems.join("\n")
    );
}

#[test]
fn there_is_exactly_one_bind_and_each_way_to_it_checks_the_address_first() {
    let sources = rust_sources();
    let binds: Vec<&str> = sources
        .iter()
        .flat_map(|(rel, text)| std::iter::repeat_n(rel.as_str(), bind_count(text)))
        .collect();
    assert_eq!(
        binds,
        ["src/loopback.rs"],
        "one bind, in the loopback module"
    );
    let text = source(&sources, "src/loopback.rs");
    // the loopback way: the check, then the one bind
    assert_in_order(
        function(text, "pub fn bind_loopback"),
        &["check_loopback(", "bind_checked("],
        "the loopback check comes before the bind",
    );
    // the TLS way (#108): the policy check, then the one bind; nothing else binds
    assert_in_order(
        function(text, "pub fn bind_mutual_tls"),
        &["check_mutual_tls_addr(", "bind_checked("],
        "the policy check comes before the bind",
    );
    let check = function(text, "pub fn check_mutual_tls_addr");
    assert!(
        check.contains("check_mutual_tls_bind("),
        "the policy module decides"
    );
    assert_eq!(callers(&sources, "bind_checked("), Vec::<&str>::new());
    assert_eq!(callers(&sources, "bind_mutual_tls("), ["src/wire_https.rs"]);
    // the only addresses the plaintext listener accepts are spelled out in one function, and it does not use `is_loopback`
    let allowed = function(text, "fn is_allowed_ip");
    assert!(allowed.contains("Ipv4Addr::LOCALHOST") && allowed.contains("Ipv6Addr::LOCALHOST"));
    assert!(
        !allowed.contains("is_loopback"),
        "127.0.0.2 and the like stay refused"
    );
}

#[test]
fn the_daemon_module_has_one_unix_listener_one_probe_and_checks_the_peer_before_it_serves() {
    let sources = rust_sources();
    let text = source(&sources, "src/daemon.rs");
    assert_eq!(daemon_problems(text), Vec::<String>::new());
    // the order of admitting a connection (`admit`): who the peer is, then the uid check; and in the accept loop
    // (`accept_loop`) a connection is admitted before any thread is spawned for it, so nothing is served before the uid check
    let from = |start: &str| &text[text.find(start).unwrap_or_else(|| panic!("{start}"))..];
    assert_in_order(
        from("fn admit<"),
        &["peer_cred(&stream)", "local_evidence(peer"],
        "who the peer is comes before the uid check",
    );
    assert_in_order(
        from("fn accept_loop("),
        &["admit(", "scope.spawn("],
        "the uid check comes before anything is served",
    );
    // the socket is born 0600 (umask) and made 0600, and the directory is checked before the path is cleared
    assert!(text.contains("umask(0o177)") && text.contains("from_mode(0o600)"));
    assert_in_order(
        from("fn run("),
        &["checked_directory(", "clear_path("],
        "the directory is checked before the path is cleared",
    );
}

#[test]
fn no_http_or_networking_crate_is_in_the_dependency_tree() {
    let deps = dependency_names("normal");
    for n in corpus::NETWORK_CRATES {
        assert!(
            !deps.iter().any(|d| d == n),
            "a networking crate is in klatch-server's dependencies: {n}"
        );
    }
    assert!(deps.len() > 10, "the tree looks empty: {deps:?}");
}

#[test]
fn the_crate_is_not_published_and_ships_through_archives_wheels_and_the_formula() {
    // Decision D1 (#1236): klatch-server is the second binary of every release archive, the platform wheels and the
    // Homebrew formula. It stays off crates.io on purpose: `cargo install klatch` keeps installing only the network-free
    // binary, and a crate that opens sockets is not a thing a user gets by accident. Publishing it later is a decision
    // that removes this line and adds `cargo publish --dry-run --locked -p klatch-server` to CI and the gate.
    let toml =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml")).unwrap();
    assert!(
        toml.lines().any(|l| l.trim() == "publish = false"),
        "klatch-server is not published to crates.io (#1236)"
    );
}

#[test]
fn the_optional_hosted_judge_transport_is_not_linked_into_the_server() {
    // The judge transport (`jev-http`: ureq, rustls, ring, webpki-roots) is an optional feature of klatch-bench, which no
    // shipped binary links (#871, #3262). Since #108 the server links rustls, ring and rustls-webpki ITSELF, for its own TLS listener, so
    // the old check (those three names absent from the server's tree) cannot stand. It is replaced by three that together
    // say more: (1) `ureq` and `webpki-roots`, the parts only the judge transport uses, are still absent from the
    // server's tree; (2) the library's own build, with its default features, links none of the five names, so the judge
    // transport does not come in with the library; (3) in the server's tree the only crate that depends on rustls is
    // klatch-server, so no other path (ureq, the library) brings it in, and ring and rustls-webpki are reached only
    // through rustls.
    let deps = dependency_names("normal,build");
    let judge = present(&deps, &["ureq", "webpki-roots"]);
    assert!(
        judge.is_empty(),
        "{judge:?} (the jev-http transport) is linked into klatch-server"
    );
    let library = tree(&["-p", "klatch", "--edges", "normal,build"]);
    let linked = present(
        &library,
        &["ureq", "rustls", "ring", "webpki-roots", "rustls-webpki"],
    );
    assert!(
        linked.is_empty(),
        "{linked:?} is in the klatch library's default build (the jev-http transport is in klatch-bench, not here)"
    );
    // a default build links no TLS at all (#3264), and `cargo tree --invert` of an absent crate is an error
    if !cfg!(feature = "remote-listeners") {
        let linked = present(&deps, &["rustls", "rustls-webpki", "ring"]);
        assert!(linked.is_empty(), "{linked:?} is linked into klatch-server");
        return;
    }
    assert_eq!(
        server_dependents("rustls"),
        ["klatch-server"],
        "who depends on rustls"
    );
    let webpki = server_dependents("rustls-webpki");
    assert!(webpki.iter().all(|d| d == "rustls"), "{webpki:?}");
    // `klatch-server` itself depends on ring for the SHA-1 of the WebSocket upgrade answer (#112; `no_network_ws.rs` checks
    // where it is named)
    let ring = server_dependents("ring");
    let ring_users = ["rustls", "rustls-webpki", "klatch-server"];
    assert!(
        ring.iter().all(|d| ring_users.contains(&d.as_str())),
        "{ring:?}"
    );
}

#[test]
fn the_only_tls_library_is_rustls_with_ring_and_no_other_crypto_or_tls_crate_is_linked() {
    // #108 (decision of #157): rustls, which was already in the tree for the optional `jev-http` judge transport.
    // OpenSSL is not linked for TLS (SQLCipher's vendored copy is the store's, behind `openssl-src`), and no second TLS
    // stack or a certificate generator is in the build: certificates are the operator's.
    let deps = dependency_names("normal,build");
    for name in ["rustls", "ring"] {
        let linked = deps.iter().any(|d| d == name);
        assert_eq!(linked, cfg!(feature = "remote-listeners"), "{name}");
    }
    let other = present(&deps, corpus::OTHER_TLS_CRATES);
    assert!(other.is_empty(), "{other:?} is linked into klatch-server");
    // the certificate generator the tests use is a dev-dependency only
    let normal = dependency_names("normal");
    assert!(
        !normal.iter().any(|d| d == "rcgen"),
        "rcgen is a dev-dependency only"
    );
}

#[test]
fn rustls_is_named_only_in_the_tls_module_and_nothing_names_a_way_to_skip_a_check() {
    let sources = rust_sources();
    let problems: Vec<String> = sources
        .iter()
        .flat_map(|(rel, text)| tls_problems(rel, text))
        .collect();
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    // the one verifier is rustls's own, built on the operator's CA file, and client authentication is its default (a
    // required certificate); the module never builds one that makes it optional; the CRL option (#1491) goes through
    // that same verifier, with expiry enforced; no second verifier is built anywhere
    let tls = source(&sources, "src/tls.rs");
    for needle in corpus::TLS_MUST_CONTAIN {
        assert!(tls.contains(needle), "src/tls.rs does not contain {needle}");
    }
    // counted by occurrence in every source file (tls.rs and tls_crl.rs included, test modules excluded): one builder call,
    // one place that installs a client verifier, and no verifier of the crate's own (the SKIPS list refuses the type
    // names; this refuses an `impl` of the trait in any spelling)
    let count = |needle: &str| count_in_shipped_code(&sources, needle);
    for (needle, want, why) in [
        (
            "WebPkiClientVerifier::builder",
            1,
            "exactly one call builds the client verifier",
        ),
        ("with_client_cert_verifier(", 1, "one place installs it"),
        (".with_crls(", 1, "the CRLs go to that one verifier"),
        (
            "impl ClientCertVerifier",
            0,
            "a verifier of the crate's own",
        ),
        ("ClientCertVerifier for", 0, "a verifier of the crate's own"),
        ("dyn ClientCertVerifier", 0, "a verifier of the crate's own"),
    ] {
        assert_eq!(count(needle), want, "{why}: {needle}");
    }
}

#[test]
fn the_key_file_checks_are_in_the_module_that_reads_the_key() {
    let sources = rust_sources();
    let read_key = function(source(&sources, "src/tls.rs"), "fn read_key");
    // opened without following a link, checked on the open file, mode and owner, and only then read
    let why = "checks come before the read";
    assert_in_order(
        read_key,
        &["O_NOFOLLOW", "mode & 0o077", "read_to_end"],
        why,
    );
    assert_in_order(read_key, &["euid()", "read_to_end"], why);
    assert!(
        !read_key.contains("{bytes") && !read_key.contains("println"),
        "no key bytes in a message"
    );
}

#[test]
fn the_documents_state_the_servers_own_claim() {
    // The claim for `klatch-server` is the one this audit backs; the shorter claim for `klatch` ("no telemetry, no
    // outbound calls") is not reused for it (#1236).
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let claim = "klatch-server opens loopback listeners only, starts no program and makes no outbound connection";
    for doc in ["SECURITY.md", "README.md"] {
        // the documents wrap their lines: compare with the whitespace folded
        let text = std::fs::read_to_string(root.join(doc)).unwrap();
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(text.contains(claim), "{doc} does not state: {claim}");
    }
}

// ---- OS-level network calls (#1781, #1783): the same scanner as the klatch crate's guard --------------------------------

#[test]
fn the_source_and_tests_make_no_os_level_network_call_but_the_allowed_ones() {
    let problems: Vec<String> = all_sources()
        .iter()
        .flat_map(|(rel, text)| net_problems(rel, text))
        .collect();
    assert!(
        problems.is_empty(),
        "an OS-level network call or name (an exact NET_ALLOWED entry with a reason is the only way to keep one):\n{}",
        problems.join("\n")
    );
}

/// Every allowance names a file that exists, its line occurs there exactly `count` times, and it has a reason: a stale or
/// widened entry fails.
#[test]
fn every_network_allowance_matches_its_real_lines() {
    let sources = all_sources();
    for a in NET_ALLOWED {
        let (_, text) = sources
            .iter()
            .find(|(rel, _)| rel == a.file)
            .unwrap_or_else(|| panic!("{} is allowed but does not exist", a.file));
        let hits = text.lines().filter(|l| l.trim() == a.line).count();
        assert_eq!(hits, a.count, "{}: the allowed line {:?}", a.file, a.line);
        assert!(a.reason.len() > 40, "{}: a reason is needed", a.file);
        assert!(
            a.file.starts_with("src/") || a.file.starts_with("tests/"),
            "{}",
            a.file
        );
    }
}

/// The allowance is a list of exact lines of exact files; growing it is a deliberate act.
#[test]
fn the_network_allowance_covers_only_its_own_lines() {
    assert_eq!(
        NET_ALLOWED.len(),
        15,
        "a new allowance needs a review and this number changed"
    );
    NET_ALLOWED.iter().for_each(assert_allowance_is_exact);
    // a call of the family that is not on an allowed line is a problem, in the daemon files too
    let files = [
        "src/daemon_peer.rs",
        "src/loopback.rs",
        "src/daemon.rs",
        "tests/wire/daemon.rs",
    ];
    for (rel, call) in files
        .iter()
        .flat_map(|rel| UNLISTED_CALLS.iter().map(move |c| (rel, c)))
    {
        assert!(!net_problems(rel, call).is_empty(), "{rel}: {call}");
    }
    // std::os::unix::net is the daemon's own: allowed in its files, a problem anywhere else without an exact entry
    let net = "use std::os::unix::net::UnixListener;\n";
    for rel in DAEMON_ONLY {
        assert!(net_problems(rel, net).is_empty(), "{rel}");
    }
    assert!(!net_problems("src/wire_http.rs", net).is_empty());
}

/// The guard reads `tests` as well as `src` (#1783).
#[test]
fn the_guard_reads_tests_as_well_as_src() {
    let rels: Vec<String> = all_sources().into_iter().map(|(r, _)| r).collect();
    for want in [
        "src/daemon.rs",
        "tests/no_network.rs",
        "tests/wire/daemon.rs",
        "tests/scan_common/mod.rs",
    ] {
        assert!(rels.iter().any(|r| r == want), "{want} is not read");
    }
}

/// Every way past the first version of the guards is reported in a file with no allowance.
#[test]
fn every_evasion_of_the_first_guard_is_flagged_here_too() {
    for (what, file, src) in net_scan::evasions() {
        assert!(
            !net_problems(file, &src).is_empty(),
            "not flagged: {what}:\n{src}"
        );
    }
}

/// A `#[path]` or `include!` that reaches a file only tests may hold is reported.
#[test]
fn a_path_or_include_of_a_test_only_file_is_flagged_here_too() {
    let protected = protected_test_files();
    assert!(protected.len() >= 2, "{protected:?}");
    for target in protected {
        for (what, file, src) in net_scan::path_evasions(target) {
            assert!(
                !net_problems(&file, &src).is_empty(),
                "not flagged: {what} of {target}:\n{src}"
            );
        }
    }
}

/// Words in strings and comments, and libc names that make no network use, are not reported.
#[test]
fn comments_strings_and_ordinary_libc_use_are_not_flagged_here() {
    for (what, src) in net_scan::clean_sources() {
        assert!(
            net_problems("src/some/new_file.rs", &src).is_empty(),
            "flagged: {what}"
        );
    }
}

/// The old line scans read the source with its comments removed by the tokenizer: a `//` in a string no longer hides the
/// rest of its line from them (#1783).
#[test]
fn the_line_scans_see_past_a_double_slash_in_a_string() {
    let text = net_scan::strip_comments("let u = \"https://x\"; let l = TcpListener::bind(a);\n");
    let problems: Vec<String> = text
        .lines()
        .flat_map(|l| line_problems("src/some/new_file.rs", code_of(l), "at"))
        .collect();
    assert!(
        problems
            .iter()
            .any(|p| p.contains("TcpListener") || p.contains("listener")),
        "{problems:?}"
    );
}

/// Only the build output is skipped, never a directory named `target` under `src` or `tests` (#1783).
#[test]
fn a_directory_named_target_under_src_is_read() {
    let evil = "fn f() { unsafe { libc::socket(libc::AF_INET, libc::SOCK_STREAM, 0) }; }\n";
    let root = temp_crate(
        "walk",
        &[
            ("src/lib.rs", "// ok\n"),
            ("src/target/mod.rs", evil),
            ("src/artifacts/mod.rs", evil),
            ("tests/corpus/t.rs", evil),
            ("target/b.rs", evil),
        ],
    );
    let files = all_sources_in(&root);
    let rels: Vec<&str> = files.iter().map(|(r, _)| r.as_str()).collect();
    for want in [
        "src/lib.rs",
        "src/target/mod.rs",
        "src/artifacts/mod.rs",
        "tests/corpus/t.rs",
    ] {
        assert!(rels.contains(&want), "{want}: {rels:?}");
    }
    assert!(!rels.contains(&"target/b.rs"), "{rels:?}");
    for (rel, text) in files.iter().filter(|(rel, _)| rel.contains("target/mod")) {
        assert!(!net_problems(rel, text).is_empty(), "{rel}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// #1882: a file an `include!` or `#[path]` pulls in from outside `src`, `tests` and `fuzz` is read, however deep, and judged like
/// the source (the `klatch` crate's guard has done this since #1869; this guard read only its own directories).
#[test]
fn a_file_included_from_outside_the_scanned_dirs_is_read_and_judged() {
    // an OS-level call (what `net_problems` judges) and a connect (what the per-file call counts judge)
    let evil = "fn f() { std::net::TcpStream::connect(a); unsafe { libc::socket(libc::AF_INET, libc::SOCK_STREAM, 0) }; }\n";
    let root = temp_crate(
        "included",
        &[
            ("src/lib.rs", "include!(\"../extra/a.rs\");\n"),
            ("extra/a.rs", "include!(\"b/net.rs\");\n"),
            ("extra/b/net.rs", evil),
        ],
    );
    let files = all_sources_in(&root);
    let rels: Vec<&str> = files.iter().map(|(r, _)| r.as_str()).collect();
    for want in ["src/lib.rs", "extra/a.rs", "extra/b/net.rs"] {
        assert!(rels.contains(&want), "{want}: {rels:?}");
    }
    let flagged: Vec<String> = files
        .iter()
        .flat_map(|(rel, text)| net_problems(rel, text))
        .collect();
    assert!(
        flagged.iter().any(|p| p.starts_with("extra/b/net.rs")),
        "the socket in the included file is not flagged: {flagged:?}"
    );
    // the comment-stripped list the call counts read follows the same includes, so the connect is counted there too
    let stripped = rust_sources_in(&root);
    let (_, text) = stripped
        .iter()
        .find(|(r, _)| r == "extra/b/net.rs")
        .unwrap_or_else(|| panic!("{:?}", stripped.iter().map(|(r, _)| r).collect::<Vec<_>>()));
    assert!(
        !net_scan::assoc_calls_aliased(text, &["TcpStream"], "connect").is_empty(),
        "the connect in the included file is not seen: {text}"
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// The sockets the loopback module makes by an alias, and every spelling of a connect or a bind, are found from tokens
/// (#1783): `pub type Stream = TcpStream;` and `pub type Listener = TcpListener;` are the way in.
#[test]
fn a_connect_or_a_bind_is_found_by_tokens_through_the_aliases_and_any_spacing() {
    assert_token_flagged(corpus::TOKEN_SPELLINGS);
    // loopback.rs may bind, but the count of binds in it is read from tokens, so a second one in any spelling is seen
    assert_bind_counts(corpus::SPELLED_BIND_COUNTS);
    // the real files pass: the one bind is in loopback.rs
    let bind_in_loopback =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/loopback.rs"))
            .unwrap();
    assert_eq!(bind_count(&net_scan::strip_comments(&bind_in_loopback)), 1);
}

/// Every way to start a program is found by identifier (#1783); the server starts none.
#[test]
fn a_program_start_is_found_by_identifier_in_every_form() {
    assert_token_flagged_in("src/some/new_file.rs", corpus::PROGRAM_STARTS);
    assert!(
        token_problems(
            "src/some/new_file.rs",
            "use std::process::ExitCode;\nfn f() { let c = \"Command::new\"; }\n"
        )
        .is_empty()
    );
}

/// A declaration is read from tokens: a comment cannot fake `#[cfg(test)]`, and a second declaration of the same file is
/// not accepted (#1783).
#[test]
fn the_declaration_of_the_daemon_tests_is_read_from_tokens_and_must_be_the_only_one() {
    let real = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/daemon.rs"))
        .unwrap();
    let names_tests = |text: &str| -> bool {
        net_problems("src/daemon.rs", text)
            .iter()
            .any(|p| p.contains("daemon_tests"))
    };
    assert!(!names_tests(&real), "the real declaration is fine");
    for (what, extra) in corpus::SECOND_DECLARATIONS {
        assert!(
            names_tests(&format!("{real}{extra}")),
            "not flagged: {what}"
        );
    }
    let faked = "/*\n#[cfg(test)]\n#[ */\n#[path = \"daemon_tests.rs\"]\nmod tests;\n";
    assert!(!declared_under_cfg_test(faked, "daemon_tests.rs"));
    assert!(declared_under_cfg_test(
        "#[ cfg ( test ) ]\n#[path = \"daemon_tests.rs\"]\nmod tests;\n",
        "daemon_tests.rs"
    ));
}

/// A `#[path]` is read whatever its extension, and a missing target is a finding (#1783).
#[test]
fn a_path_is_read_whatever_its_extension_and_a_missing_target_is_a_finding() {
    for (what, rel, src) in corpus::BAD_PATH_TARGETS {
        assert!(!net_problems(rel, src).is_empty(), "not flagged: {what}");
    }
}

/// The shared tokenizer matches rustc on the lexer edge cases, keeps step on every file of this crate, and so the
/// `ring_paths` reading of `scan_common` no longer trips on `'\\''` or a C string (#1783).
#[test]
fn the_tokenizer_matches_rustc_and_ring_paths_uses_it() {
    net_scan::check_lexer_cases();
    for (rel, text) in all_sources() {
        assert!(
            net_scan::brackets_balance(&text),
            "the brackets of {rel} do not balance in the tokens"
        );
    }
    for (src, want) in corpus::RING_PATH_CASES {
        assert_eq!(ring_paths(src), *want, "{src}");
    }
}

/// A connect or a bind through any name the file gives a socket type is judged like the original (#1783): `use .. as`,
/// `type X = ..`, an alias of an alias, for the loopback aliases and the std types.
#[test]
fn a_connect_or_a_bind_through_any_alias_name_is_judged_like_the_original() {
    assert_token_flagged(corpus::ALIAS_SPELLINGS);
    // the bind count sees the alias names too
    assert_bind_counts(corpus::ALIASED_BIND_COUNTS);
    // an unrelated alias is not a socket
    assert!(
        token_problems(
            "src/wire_http.rs",
            "type M = std::collections::HashMap<u8, u8>;\nfn f() { M::new(); }\n"
        )
        .is_empty()
    );
}

/// An invisible mark that rustc reads as white space, between path segments, hides nothing from the guard (#1783).
#[test]
fn a_whitespace_mark_between_path_segments_hides_no_socket_call() {
    assert_token_flagged_in("src/wire_http.rs", corpus::WHITESPACE_MARKS);
}

/// A `Cargo.toml` that points the build script or a target at a `.rs` file the guard does not read is refused (#1790
/// item 6): the planted cases are refused, naming the key and the path, and this crate's own manifest passes.
#[test]
fn a_manifest_key_that_names_an_unscanned_source_file_is_refused() {
    net_scan::check_manifest_cases(Path::new(env!("CARGO_TARGET_TMPDIR")));
    let found = net_scan::manifest_problems(Path::new(env!("CARGO_MANIFEST_DIR")));
    assert!(found.is_empty(), "{found:?}");
}

/// Source that is not valid Rust (an attribute never closed) is a finding, not a panic of the scanner.
#[test]
fn an_attribute_that_is_never_closed_is_a_finding_not_a_panic() {
    net_scan::check_unclosed_attributes();
}

/// Each planted case a mutant of the guard once passed is judged right (#1840): the names never allowed, the daemon-only
/// names, a skip name in a `_tests.rs` file, a token-only violation through `file_problems`, a reversed order.
#[test]
fn every_planted_name_and_order_is_judged_where_it_stands() {
    assert_planted_judgments();
}

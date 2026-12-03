//! The tests of the network scan itself: what it flags in planted sources, what it lets through, and that the pattern
//! lists keep the calls they must catch. Moved here from `no_telemetry.rs` (#1441, a behaviour-preserving split by
//! responsibility).

use std::path::Path;

use super::allowed::{net_problems, protected_files};
use super::{
    SOCKETS, all_sources, corpus, manifest, never, parent_text, rel_of, std_net_socket_item,
    std_net_socket_paths,
};
use crate::net_scan;

#[test]
fn every_network_pattern_is_flagged_in_a_throwaway_source() {
    for (what, src) in corpus::flagged_snippets() {
        let found = net_problems("src/some/new_file.rs", &src, &never);
        assert!(!found.is_empty(), "not flagged: {what}:\n{src}");
    }
}

/// Every way past the first version of the guard (#1783) is reported, in a file with no allowance.
#[test]
fn every_evasion_of_the_first_guard_is_flagged() {
    for (what, file, src) in net_scan::evasions() {
        let found = net_problems(file, &src, &never);
        assert!(!found.is_empty(), "not flagged: {what}:\n{src}");
    }
}

/// A `#[path]` to a Rust file that exists and is not protected is fine (the integration tests share `test_dir.rs`); one
/// to a file that is not Rust, or that is not there, is reported (#1783).
#[test]
fn a_path_is_read_whatever_its_extension_and_a_missing_target_is_a_finding() {
    let shared = "#[path = \"../src/store/test_dir.rs\"]\nmod test_dir;\n";
    assert!(net_problems("tests/x.rs", shared, &never).is_empty());
    for (what, file, src) in corpus::PLANTED_PATH_TARGETS {
        assert!(
            !net_problems(file, src, &never).is_empty(),
            "not flagged: {what}"
        );
    }
}

/// A `#[path]` or `include!` that reaches a protected test-only file is reported, whichever file does it.
#[test]
fn a_path_or_include_of_a_protected_test_only_file_is_flagged() {
    let protected = protected_files();
    assert!(protected.len() >= 8, "{protected:?}");
    for target in protected {
        for (what, file, src) in net_scan::path_evasions(target) {
            let found = net_problems(&file, &src, &never);
            assert!(!found.is_empty(), "not flagged: {what} of {target}:\n{src}");
        }
    }
}

/// Words in strings and comments, and libc names that make no network use, are not reported.
#[test]
fn comments_strings_and_ordinary_libc_use_are_not_flagged() {
    for (what, src) in net_scan::clean_sources() {
        let found = net_problems("src/some/new_file.rs", &src, &never);
        assert!(found.is_empty(), "flagged: {what}: {found:?}");
    }
}

/// The tokenizer reads every string and char literal form, comment and lifetime the way rustc does (#1783): a lexer that
/// gets out of step after one hides the code that follows.
#[test]
fn the_tokenizer_matches_rustc_on_the_lexer_edge_cases() {
    net_scan::check_lexer_cases();
}

/// A `Cargo.toml` that points the build script or a target at a `.rs` file the guard does not read is refused (#1790
/// item 6): the planted cases are refused, naming the key and the path, and this crate's own manifest passes.
#[test]
fn a_manifest_key_that_names_an_unscanned_source_file_is_refused() {
    net_scan::check_manifest_cases(Path::new(env!("CARGO_TARGET_TMPDIR")));
    let found = net_scan::manifest_problems(&manifest(""));
    assert!(found.is_empty(), "{found:?}");
}

/// The scanner reads a source as tokens: what a line search could not.
#[test]
fn the_scanner_reads_tokens_not_lines() {
    use net_scan::*;
    // a // in a string does not hide the rest of the line, and a comment does not make code
    let f = findings("let _u = \"//\"; unsafe { libc::connect(1, 2, 3) }; // libc::bind\n");
    assert_eq!(f.len(), 1, "{f:?}");
    assert!(f[0].what.contains("connect"));
    // the line of a finding is the line of the token, across a split path
    let split = "fn f() {\n    unsafe {\n        libc\n            ::\n            socket(1, 2, 3)\n    };\n}\n";
    assert_eq!(
        findings(split).iter().map(|x| x.line).collect::<Vec<_>>(),
        [3]
    );
    // an alias is followed, and only libc's own aliases
    assert_eq!(
        findings("use libc as l;\nfn f() { l::socket(1, 2, 3); }\n").len(),
        1
    );
    assert!(findings("use other as l;\nfn f() { l::socket(1, 2, 3); }\n").is_empty());
    // comments are stripped with the line count kept, strings stay
    let stripped = strip_comments("a // x\nb /* y\nz */ c \"//\"\n");
    assert_eq!(stripped.lines().count(), 3);
    assert!(strip_comments("let u = \"//\"; // x\n").contains("\"//\""));
    assert!(!strip_comments("let u = 1; // x\n").contains('x'));
    // a #[path] and an include! are resolved against the file that names them
    let targets = path_targets("#[path = \"a/b.rs\"] mod m;\ninclude!(\"c.rs\");\n");
    assert_eq!(
        targets,
        [(1, "a/b.rs".to_string()), (2, "c.rs".to_string())]
    );
    assert_eq!(resolve_relative("src/x/y.rs", "../z/w.rs"), "src/z/w.rs");
    assert_eq!(resolve_relative("src/x.rs", "x/w.rs"), "src/x/w.rs");
}

#[test]
fn the_source_makes_no_os_level_network_call() {
    let mut problems = Vec::new();
    for (path, text) in all_sources() {
        problems.extend(net_problems(&rel_of(&path), &text, &parent_text));
    }
    assert!(
        problems.is_empty(),
        "an OS-level network call or name in the source (add an exact NET_ALLOWED entry with a reason only if it is \
         a test fixture with no network, never for shipped code):\n{}",
        problems.join("\n")
    );
}

/// The calls the ticket names are in the list: dropping one makes this fail (and its throwaway snippet too).
#[test]
fn the_network_pattern_lists_keep_the_calls_they_must_catch() {
    use net_scan::*;
    for (list, want) in [
        (LIBC_NET_CALLS, corpus::MUST_CATCH_CALLS),
        (LIBC_SPAWN_CALLS, corpus::MUST_CATCH_SPAWNS),
        (LIBC_NET_PREFIXES, corpus::MUST_CATCH_PREFIXES),
        (LIBC_NET_NAMES, &["socklen_t"]),
        (RESOLVERS, corpus::MUST_CATCH_RESOLVERS),
        (SOCKETS.as_slice(), corpus::MUST_CATCH_SOCKETS),
    ] {
        for name in want {
            assert!(list.contains(name), "{name}");
        }
    }
    for module in [
        ["tokio", "net"].as_slice(),
        &["mio", "net"],
        &["socket2"],
        &["nix", "sys", "socket"],
        &["rustix", "net"],
    ] {
        assert!(NET_MODULES.contains(&module), "{module:?}");
    }
}

/// The same reading, on throwaway sources: a socket item out of `std::net` is reported however it is written.
#[test]
fn std_net_socket_items_are_found_by_path_however_they_are_written() {
    let found = |src: &str| !std_net_socket_paths("src/some/new_file.rs", src).is_empty();
    for src in corpus::STD_NET_SOCKET_SOURCES {
        assert!(found(src), "{src}");
    }
    for src in corpus::STD_NET_ADDRESS_SOURCES {
        assert!(!found(src), "{src}");
    }
    // the client's HTTP file may name TcpStream and nothing else of the kind
    let segs = |p: &str| p.split("::").map(str::to_string).collect::<Vec<_>>();
    assert_eq!(
        std_net_socket_item("src/client/http.rs", &segs("std::net::TcpStream")),
        None
    );
    assert!(std_net_socket_item("src/client/http.rs", &segs("std::net::UdpSocket")).is_some());
}

/// Source that is not valid Rust (an attribute never closed) is a finding, not a panic of the scanner (#1783).
#[test]
fn an_attribute_that_is_never_closed_is_a_finding_not_a_panic() {
    net_scan::check_unclosed_attributes();
}

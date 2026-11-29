//! R24 (#80): no telemetry, no third-party calls, no unverified remote installer. This is an audit by inspection: it
//! checks what the binary could do (its dependencies and its source), not what it did on one run, and it cannot prove a
//! negative about code it does not read. What it pins is that nothing in klatch opens a network connection or runs a
//! network program, and that the documents never tell anyone to pipe a downloaded script into a shell.
//!
//! A tripwire, not a proof (#1787): the scans read source text with a tokenizer (`tests/net_scan`), so they stop the
//! obvious and the cheap evasions, and they cannot see what macros build from names, `crate::` or re-exported paths,
//! `cfg_attr`, `include!(concat!(..))`, a build script that emits `cargo:rustc-cfg=test`, or symbols resolved at run time.
//! The real boundary is the dependency-tree tests (no networking crate in the tree or in `Cargo.lock`), the exact-line
//! allowlists with their reasons, and review. `net_scan/mod.rs` says the same at more length.
//!
//! The rules live in `tests/telemetry_guard` (the file lists, the allowances, the scans and the planted sources); the
//! tests that hold the crate to them are here.

mod net_scan;
mod telemetry_guard;

use std::path::{Path, PathBuf};
use std::process::Command;

use telemetry_guard::allowed::{NET_ALLOWED, net_allowance_for, net_problems, protected_files};
use telemetry_guard::corpus;
use telemetry_guard::programs::{
    FIXED_PATH_SPAWNERS, PROGRAM_FILES, TEST_ONLY_SPAWNERS, command_problems, is_test_only_spawner,
};
use telemetry_guard::{
    CLIENT_CONNECTS, NETWORK, SOCKETS, all_sources, client_feature_problems,
    declared_under_cfg_test, feature_bodies, feature_bodies_of, installer_url_problems, manifest,
    may_connect_tcp, may_connect_unix_socket, may_open_loopback_socket, module_name,
    network_crates_in, parent_text, pipes_a_download_into_a_shell, rel_of, repo,
    std_net_socket_item, std_net_socket_paths, tree_crates, walk_rs,
};

/// A parent that declares nothing (a throwaway source has no parent).
fn never(_: &str) -> Option<String> {
    None
}

#[test]
fn no_networking_crate_is_in_the_dependency_tree() {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let out = Command::new(cargo)
        .args([
            "tree",
            "-p",
            "klatch",
            "--edges",
            "normal",
            "--prefix",
            "none",
            "--offline",
        ])
        .current_dir(manifest(""))
        .output()
        .expect("run cargo tree");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let tree = String::from_utf8(out.stdout).unwrap();
    let deps = tree_crates(&tree);
    let found = network_crates_in(&deps);
    assert!(
        found.is_empty(),
        "a networking crate is in klatch's dependencies: {found:?}"
    );
    assert!(deps.len() > 20, "the tree looks empty: {deps:?}");
}

/// Every name of the networking list is refused when it is in a tree, and only the exact crate name counts (#1840 found
/// that nothing planted a name of the server's list; this is the same check for this list).
#[test]
fn every_networking_crate_is_refused_in_a_planted_tree() {
    for n in NETWORK {
        let tree = format!("klatch v0.2.0 (/x)\nserde v1.0.0\n{n} v1.0.0\nlibc v0.2.0\n");
        assert_eq!(network_crates_in(&tree_crates(&tree)), [*n], "{n}");
    }
    let clean = "klatch v0.2.0 (/x)\nserde v1.0.0\nhyperlocal-free v1.0.0\nnixpkg v0.1.0\n";
    assert!(network_crates_in(&tree_crates(clean)).is_empty());
}

#[test]
fn the_source_runs_only_the_programs_it_is_known_to_run() {
    let mut problems = Vec::new();
    for (path, text) in all_sources() {
        problems.extend(command_problems(&rel_of(&path), &text));
    }
    assert!(
        problems.is_empty(),
        "a program is started that this file may not start:\n{}",
        problems.join("\n")
    );
}

#[test]
fn every_network_pattern_is_flagged_in_a_throwaway_source() {
    for (what, src) in corpus::flagged_snippets() {
        let found = net_problems("src/some/new_file.rs", &src, &never);
        assert!(!found.is_empty(), "not flagged: {what}:\n{src}");
    }
}

/// The guard reads `build.rs`, `tests` and `fuzz` as well as `src` (#1783): `build.rs` runs on the machine of whoever
/// installs the crate, and the others are code the project runs.
#[test]
fn the_guard_reads_build_rs_tests_and_fuzz_as_well_as_src() {
    let rels: Vec<String> = all_sources().iter().map(|(p, _)| rel_of(p)).collect();
    for want in [
        "build.rs",
        "tests/no_telemetry.rs",
        "tests/net_scan/mod.rs",
        "src/lib.rs",
    ] {
        assert!(
            rels.iter().any(|r| r == want),
            "{want} is not read: {} files",
            rels.len()
        );
    }
    for dir in ["fuzz/", "tests/"] {
        assert!(rels.iter().any(|r| r.starts_with(dir)), "{dir} is not read");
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

/// The brackets of every Rust file of the repository balance token by token: a lexer that was out of step on a real file
/// would hide or invent some.
#[test]
fn the_tokenizer_keeps_step_on_every_rust_file_of_the_repository() {
    let mut files = Vec::new();
    for dir in corpus::TOKENIZED_DIRS {
        walk_rs(&manifest(dir), &mut files);
    }
    assert!(files.len() > 300, "{} files", files.len());
    for p in files {
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(
            net_scan::brackets_balance(&text),
            "the brackets of {} do not balance in the tokens",
            p.display()
        );
    }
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

/// How many lines of `text` are exactly `line`, a trailing `//` comment aside.
fn exact_line_hits(text: &str, line: &str) -> usize {
    text.lines()
        .filter(|l| l.split("//").next().unwrap_or("").trim() == line)
        .count()
}

/// Every allowance names a file that exists, and its line occurs exactly once there: a stale or widened entry fails.
#[test]
fn every_network_allowance_matches_exactly_one_real_line() {
    for a in NET_ALLOWED {
        let text = std::fs::read_to_string(manifest(a.file))
            .unwrap_or_else(|_| panic!("{} is allowed but does not exist", a.file));
        let hits = exact_line_hits(&text, a.line);
        assert_eq!(hits, a.count, "{}: the allowed line {:?}", a.file, a.line);
        assert!(a.reason.len() > 40, "{}: a reason is needed", a.file);
        assert!(
            a.test_only,
            "{}: only a test fixture may be allowed here",
            a.file
        );
        let declared_test =
            parent_text(a.file).is_some_and(|t| declared_under_cfg_test(&t, module_name(a.file)));
        assert!(
            a.file.starts_with("tests/") || declared_test,
            "{}: not a test crate and not declared #[cfg(test)] by its parent",
            a.file
        );
    }
}

/// The same line in another file, or a changed line, is not the allowed line.
fn assert_allowance_is_exact(file: &str, line: &str, declared: &dyn Fn(&str) -> Option<String>) {
    assert!(
        net_allowance_for(file, &format!("    {line}  "), declared).is_some(),
        "{line}"
    );
    for other in corpus::NOT_THE_ALLOWED_FILE {
        assert!(
            net_allowance_for(other, line, declared).is_none(),
            "{other}: {line}"
        );
    }
    // a changed line, or a second call on it, is not the allowed line
    let swapped = line
        .replace("net::", "net2::")
        .replace("AF_UNIX", "AF_INET")
        .replace("SOCK_STREAM", "SOCK_DGRAM");
    for changed in [
        format!("{line} libc::connect(1, 2, 3);"),
        format!("{line}x"),
        swapped,
    ] {
        if changed != line {
            assert!(
                net_allowance_for(file, &changed, declared).is_none(),
                "{changed}"
            );
        }
    }
}

/// The allowance is for one line of one file, declared one way. It is the whole list, and growing it is a deliberate act.
#[test]
fn the_network_allowance_is_five_exact_lines_and_covers_nothing_else() {
    assert_eq!(
        NET_ALLOWED.len(),
        5,
        "a new allowance needs a review and this number changed"
    );
    let declared = |_: &str| Some("#[cfg(test)]\nmod tests;\n".to_string());
    let plain = |_: &str| Some("mod tests;\n".to_string());
    for a in NET_ALLOWED {
        assert_allowance_is_exact(a.file, a.line, &declared);
        // a module file needs its parent to declare it under cfg(test); a test crate (under tests/) is its own root
        if !a.file.starts_with("tests/") {
            assert!(
                net_allowance_for(a.file, a.line, &plain).is_none(),
                "declared without cfg(test)"
            );
            assert!(
                net_allowance_for(a.file, a.line, &never).is_none(),
                "not declared"
            );
        }
        // and every other network call in the allowed file is still a problem
        for call in corpus::CALLS_IN_AN_ALLOWED_FILE {
            assert!(
                !net_problems(a.file, &format!("{call}\n"), &declared).is_empty(),
                "{call}"
            );
        }
    }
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

/// `std::net` is read by paths (a `use` tree, braces and all, or an inline path), not by lines of text: only addresses may
/// come out of it, apart from the allowances.
#[test]
fn std_net_is_only_used_to_read_addresses() {
    for (path, text) in all_sources() {
        let rel = rel_of(&path);
        if may_open_loopback_socket(&rel) {
            continue;
        }
        let lines: Vec<&str> = text.lines().collect();
        for line in std_net_socket_paths(&rel, &text) {
            let raw = lines.get(line.wrapping_sub(1)).copied().unwrap_or("");
            assert!(
                net_allowance_for(&rel, raw, &parent_text).is_some(),
                "{}:{line}: {raw}",
                path.display()
            );
        }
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

/// The real Jev transport is an outbound network capability, so no default build may carry it: the feature is not in
/// `default`, `client` or `cli`, and no shipped feature turns on the HTTP client (#871).
#[test]
fn the_optional_jev_http_transport_is_in_no_default_feature() {
    let shipped = feature_bodies();
    for name in ["default", "client", "cli"] {
        let body = shipped
            .get(name)
            .unwrap_or_else(|| panic!("no feature {name}"));
        assert!(
            !body.contains("jev-http") && !body.contains("ureq"),
            "{name} turns on the Jev HTTP client: {body}"
        );
    }
    assert!(
        shipped["jev-http"].contains("dep:ureq"),
        "jev-http is where the HTTP client comes in"
    );
}

/// The Rust client's socket connect (#1095) is a feature of its own: no default feature turns it on, so the shipped
/// `klatch` binary contains no socket code, and it brings in nothing but the client.
#[test]
fn the_client_socket_is_in_no_default_feature() {
    let problems = client_feature_problems(
        &feature_bodies(),
        "client-socket",
        &["default", "client", "cli"],
    );
    assert!(problems.is_empty(), "{problems:?}");
}

/// The Rust client's HTTP connect (#1122) is a feature of its own, like the socket connect: no default feature turns it
/// on, so the shipped `klatch` binary (and so every wheel, the npm package and the Homebrew build, which build with the
/// default features) contains no network socket type, and it brings in nothing but the client.
#[test]
fn the_client_http_is_in_no_default_feature() {
    let problems = client_feature_problems(&feature_bodies(), "client-http", &[]);
    assert!(problems.is_empty(), "{problems:?}");
}

/// The feature checks refuse a planted manifest that turns a client connect on by default, or gives it more than the
/// client (nothing planted a manifest before).
#[test]
fn a_planted_manifest_that_turns_a_client_connect_on_is_refused() {
    let ok = "[features]\ndefault = [\"cli\"]\ncli = [\"client\"]\nclient = []\nclient-socket = [\"client\"]\nclient-http = [\"client\"]\n";
    for (feature, names) in [
        ("client-socket", ["default", "client", "cli"].as_slice()),
        ("client-http", &[]),
    ] {
        assert!(
            client_feature_problems(&feature_bodies_of(ok), feature, names).is_empty(),
            "{feature}"
        );
        for bad in [
            ok.replace(
                "default = [\"cli\"]",
                &format!("default = [\"cli\", \"{feature}\"]"),
            ),
            ok.replace(
                "cli = [\"client\"]",
                &format!("cli = [\n    \"client\",\n    \"{feature}\",\n]"),
            ),
            ok.replace(
                &format!("{feature} = [\"client\"]"),
                &format!("{feature} = [\"client\", \"dep:ureq\"]"),
            ),
            ok.replace(&format!("{feature} = [\"client\"]\n"), ""),
        ] {
            assert!(
                !client_feature_problems(&feature_bodies_of(&bad), feature, names).is_empty(),
                "{bad}"
            );
        }
    }
    // the HTTP connect may be turned on by no other feature at all, not only the shipped ones
    let other = format!("{ok}extra = [\"client-http\"]\n");
    assert!(!client_feature_problems(&feature_bodies_of(&other), "client-http", &[]).is_empty());
}

/// The allowance for `TcpStream` is for one file, declared one way; the same file elsewhere or another file is not it.
#[test]
fn only_the_client_http_file_may_name_a_tcp_stream() {
    assert!(may_connect_tcp("src/client/http.rs"));
    for other in [
        "src/client/socket.rs",
        "src/client.rs",
        "src/jev/http.rs",
        "src/gateway/http.rs",
        "src/client/http/tests.rs",
    ] {
        assert!(!may_connect_tcp(other), "{other}");
    }
}

/// Each client connect may name only its own socket type, and the two allowances are the whole list.
#[test]
fn each_client_connect_may_name_only_its_own_socket_type() {
    assert_eq!(CLIENT_CONNECTS.len(), 2);
    for c in CLIENT_CONNECTS {
        // the declaration that keeps the file optional names the feature that no default build turns on
        assert!(
            c.attr.contains(&format!("feature = \"{}\"", c.feature)),
            "{}",
            c.file
        );
        for socket in SOCKETS {
            let allowed = telemetry_guard::socket_allowed(c.file, socket);
            assert_eq!(allowed, socket == c.socket, "{}: {socket}", c.file);
        }
    }
    assert!(may_connect_unix_socket("src/client/socket.rs"));
    assert!(!may_connect_unix_socket("src/client/http.rs"));
}

#[test]
fn the_documents_never_tell_anyone_to_pipe_a_download_into_a_shell() {
    for doc in [
        "README.md",
        "UNINSTALL.md",
        "RELEASING.md",
        "CONTRIBUTING.md",
        "SECURITY.md",
        "install/install.sh",
    ] {
        let text = std::fs::read_to_string(repo(doc)).unwrap();
        for (n, line) in text.lines().enumerate() {
            assert!(
                !pipes_a_download_into_a_shell(line),
                "{doc}:{}: pipes a download into a shell: {line}",
                n + 1
            );
        }
    }
}

#[test]
fn the_installer_talks_only_to_github() {
    let script = std::fs::read_to_string(repo("install/install.sh")).unwrap();
    let problems = installer_url_problems(&script);
    assert!(problems.is_empty(), "{problems:?}");
}

/// The document and installer checks refuse planted lines (nothing planted one before).
#[test]
fn a_planted_piped_download_and_a_planted_installer_host_are_refused() {
    for line in corpus::PIPED_DOWNLOADS {
        assert!(pipes_a_download_into_a_shell(line), "{line}");
    }
    for line in corpus::NOT_PIPED_DOWNLOADS {
        assert!(!pipes_a_download_into_a_shell(line), "{line}");
    }
    for line in corpus::BAD_INSTALLER_URLS {
        assert!(!installer_url_problems(line).is_empty(), "{line}");
    }
    for line in corpus::GOOD_INSTALLER_URLS {
        assert!(installer_url_problems(line).is_empty(), "{line}");
    }
}

const EXEMPT_PATH: &str = "src/a/survivor_tests.rs";

fn exempt_with(rel: &str, parent: &dyn Fn(&str) -> Option<String>) -> bool {
    is_test_only_spawner(rel, &[EXEMPT_PATH], parent)
}

/// A parent whose text is `text`.
fn parent_of(text: &'static str) -> impl Fn(&str) -> Option<String> {
    move |_: &str| Some(text.to_string())
}

#[test]
fn a_test_module_is_exempt_only_by_exact_path_and_only_when_declared_under_cfg_test() {
    let declared = parent_of("#[cfg(test)]\nmod survivor_tests;\n");
    assert!(exempt_with(EXEMPT_PATH, &declared));
    // the same file name in another directory is not exempt, whatever its parent says
    for other in [
        "src/b/survivor_tests.rs",
        "src/a/b/survivor_tests.rs",
        "src/a/survivor_tests.rs.bak",
    ] {
        assert!(!exempt_with(other, &declared), "{other}");
    }
    // listed, but the parent declares it without #[cfg(test)], with cfg(not(test)), or not at all
    for text in [
        "mod survivor_tests;\n",
        "#[cfg(not(test))]\nmod survivor_tests;\n",
        "#[cfg(test)]\nmod other_tests;\n",
        "#[cfg(test)]\nfn f() {}\nmod survivor_tests;\n",
    ] {
        assert!(!exempt_with(EXEMPT_PATH, &parent_of(text)), "{text}");
    }
    assert!(!exempt_with(EXEMPT_PATH, &never));
    // another attribute between the cfg and the module is fine
    assert!(exempt_with(
        EXEMPT_PATH,
        &parent_of("#[cfg(test)]\n#[allow(dead_code)]\nmod survivor_tests;\n")
    ));
}

#[test]
fn every_listed_test_only_spawner_exists_and_is_declared_under_cfg_test_in_the_real_source() {
    for rel in TEST_ONLY_SPAWNERS {
        assert!(
            manifest(rel).is_file(),
            "{rel} is listed but does not exist: remove it from TEST_ONLY_SPAWNERS"
        );
        assert!(
            is_test_only_spawner(rel, TEST_ONLY_SPAWNERS, &parent_text),
            "{rel}: its parent does not declare it as #[cfg(test)] mod ...;"
        );
    }
}

#[test]
fn a_fixed_path_spawner_is_exempt_by_exact_path_and_runs_exactly_one_program() {
    let call = "fn f() { let mut c = Command::new(program); }";
    assert!(command_problems("src/harness/ps_snapshot.rs", call).is_empty());
    for other in ["src/harness/other.rs", "src/x/src/harness/ps_snapshot.rs"] {
        assert!(!command_problems(other, call).is_empty(), "{other}");
    }
    for rel in FIXED_PATH_SPAWNERS {
        let text = std::fs::read_to_string(manifest(rel)).expect("a listed spawner exists");
        assert_eq!(text.matches("Command::new(").count(), 1, "{rel}");
    }
}

/// A throwaway crate directory under cargo's temporary directory, with these files.
fn temp_crate(tag: &str, files: &[(&str, &str)]) -> PathBuf {
    let root =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("guard-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for (rel, text) in files {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    root
}

/// Only the build output is skipped, where cargo puts it: a directory named `target`, `corpus` or `artifacts` under `src`,
/// `tests` or `fuzz` is source and is read, and what it holds is judged like any other file (#1783).
#[test]
fn only_the_build_output_directories_are_skipped_never_a_directory_of_that_name_under_src() {
    let evil = "fn f() { unsafe { libc::socket(libc::AF_INET, libc::SOCK_STREAM, 0) }; std::net::TcpStream::connect(a); std::process::Command::new(\"curl\"); }\n";
    let read = [
        "src/lib.rs",
        "src/target/mod.rs",
        "src/artifacts/mod.rs",
        "src/corpus/x.rs",
        "tests/target/t.rs",
        "fuzz/fuzz_targets/f.rs",
        "fuzz/src/target/g.rs",
        "build.rs",
    ];
    let skipped = [
        "fuzz/corpus/c.rs",
        "fuzz/target/t.rs",
        "fuzz/artifacts/a.rs",
        "target/b.rs",
    ];
    let ok = ["src/lib.rs", "fuzz/fuzz_targets/f.rs", "build.rs"];
    let files: Vec<(&str, &str)> = read
        .iter()
        .chain(&skipped)
        .map(|f| {
            (
                *f,
                if ok.contains(f) {
                    "fn main() {}\n"
                } else {
                    evil
                },
            )
        })
        .collect();
    let root = temp_crate("walk", &files);
    let found: Vec<String> = net_scan::crate_sources(&root)
        .iter()
        .map(|p| p.strip_prefix(&root).unwrap().display().to_string())
        .collect();
    for want in read {
        assert!(
            found.iter().any(|f| f == want),
            "{want} is not read: {found:?}"
        );
    }
    for skip in skipped {
        assert!(
            !found.iter().any(|f| f == skip),
            "{skip} is the build output and is read: {found:?}"
        );
    }
    // and what src/target/mod.rs holds is a problem, three ways
    let text = std::fs::read_to_string(root.join("src/target/mod.rs")).unwrap();
    assert!(net_problems("src/target/mod.rs", &text, &never).len() >= 3);
    assert!(!command_problems("src/target/mod.rs", &text).is_empty());
    let _ = std::fs::remove_dir_all(&root);
}

/// `build.rs` runs on the machine of whoever installs the crate, and `tests` and `fuzz` run in the project: sockets,
/// `std::net`, and programs are judged there like in `src` (#1783).
#[test]
fn build_rs_tests_and_fuzz_get_every_check_src_gets() {
    let curl = "fn main() { std::process::Command::new(\"curl\"); }\n";
    for file in ["build.rs", "tests/new_test.rs", "fuzz/fuzz_targets/new.rs"] {
        for (what, src) in corpus::PLANTED_OUTSIDE_SRC {
            assert!(
                !net_problems(file, src, &never).is_empty(),
                "{file}: {what}"
            );
        }
        assert!(!command_problems(file, curl).is_empty(), "{file}: curl");
    }
    // the program lists still let the build script read the commit, and a test crate run its helpers
    let git = "fn f() { Command::new(\"git\"); }\n";
    assert!(command_problems("build.rs", "fn main() { Command::new(\"git\"); }\n").is_empty());
    let helpers = "fn f() { Command::new(\"ps\"); Command::new(bin); }\n";
    assert!(command_problems("tests/new_test.rs", helpers).is_empty());
    for file in ["fuzz/fuzz_targets/new.rs", "src/other.rs"] {
        assert!(!command_problems(file, git).is_empty(), "{file}");
    }
}

/// Whether the file at `rel` may start what `src` starts.
fn runs_cleanly(rel: &str, src: &str) -> bool {
    command_problems(rel, src).is_empty()
}

/// Every way to start a program that is not `Command::new("literal")` called at once, and a name allowed in one file is
/// not allowed in another, nor outside test code where it is a test helper (#1783).
#[test]
fn programs_are_found_by_identifier_and_each_name_is_allowed_only_where_it_is_listed() {
    for (what, src) in corpus::PLANTED_PROGRAM_STARTS {
        assert!(
            !runs_cleanly("src/some/new_file.rs", src),
            "not flagged: {what}"
        );
    }
    // sh is listed for three files, and only inside #[cfg(test)] items there
    let outside = "fn f() { std::process::Command::new(\"sh\").arg(\"-c\"); }\n";
    let inside =
        "#[cfg(test)]\nmod tests { fn f() { std::process::Command::new(\"sh\").arg(\"-c\"); } }\n";
    for rel in [
        "src/harness/process.rs",
        "src/keys/linux.rs",
        "src/proof/filelimit.rs",
    ] {
        assert!(!runs_cleanly(rel, outside), "{rel} outside test code");
        assert!(runs_cleanly(rel, inside), "{rel} inside test code");
    }
    assert!(
        !runs_cleanly("src/gateway/claude_judge.rs", inside),
        "claude_judge may not run sh"
    );
    // git is the member scope's and the build script's; claude is two files'; a name does not travel to another file
    let run = |p: &str| format!("fn f() {{ Command::new(\"{p}\"); }}\n");
    assert!(runs_cleanly("src/member/scope.rs", &run("git")));
    assert!(!runs_cleanly("src/keys/linux.rs", &run("git")));
    assert!(!runs_cleanly("src/codex.rs", &run("claude")));
    // every entry of the table is a real call of a real file
    for (prog, file, _) in PROGRAM_FILES {
        let text = std::fs::read_to_string(manifest(file))
            .unwrap_or_else(|_| panic!("{file} does not exist"));
        let found = net_scan::command_uses(&text)
            .iter()
            .any(|u| matches!(u, net_scan::CommandUse::Call { program: Some(p), .. } if p == prog));
        assert!(found, "{file} never starts {prog}: remove the entry");
    }
}

/// Declarations are read from tokens: a comment, odd spacing or a second declaration cannot fake the one that is
/// required (#1783).
#[test]
fn a_declaration_is_read_from_tokens_and_must_be_the_only_one() {
    let survivor = |text: &str| declared_under_cfg_test(text, "survivor_tests");
    // the commented-out attribute trick, a line comment, a string; a second declaration, unconditional or not
    for faked in [
        "/*\n#[cfg(test)]\n#[ */\nmod survivor_tests;\n",
        "// #[cfg(test)]\nmod survivor_tests;\n",
        "const S: &str = \"#[cfg(test)]\";\nmod survivor_tests;\n",
        "#[cfg(test)]\nmod survivor_tests;\nmod survivor_tests;\n",
        "mod survivor_tests;\n#[cfg(test)]\nmod survivor_tests;\n",
    ] {
        assert!(!survivor(faked), "{faked}");
    }
    // spacing and other attributes between are fine
    assert!(survivor(
        "#[ cfg ( test ) ]\n#[allow(dead_code)]\npub(crate) mod survivor_tests ;\n"
    ));
    // the feature declarations of the client files
    let attr = "cfg(all(unix, feature = \"client-socket\"))";
    let socket = |text: &str| net_scan::declared_with_attr(text, "socket", attr);
    let ok = "#[cfg(all(unix, feature = \"client-socket\"))]\nmod socket;\n";
    assert!(socket(ok));
    for faked in [
        "/*\n#[cfg(all(unix, feature = \"client-socket\"))]\n#[ */\nmod socket;\n".to_string(),
        format!("{ok}mod socket;\n"),
        "mod socket;\n".to_string(),
    ] {
        assert!(!socket(&faked), "{faked}");
    }
    // the real parents still pass
    assert!(may_connect_unix_socket("src/client/socket.rs"));
    assert!(may_connect_tcp("src/client/http.rs"));
}

/// Source that is not valid Rust (an attribute never closed) is a finding, not a panic of the scanner (#1783).
#[test]
fn an_attribute_that_is_never_closed_is_a_finding_not_a_panic() {
    net_scan::check_unclosed_attributes();
}

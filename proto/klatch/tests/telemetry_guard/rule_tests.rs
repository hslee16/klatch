//! The tests of the manifest, installer and dependency-tree rules, each run on planted text and, where there is one, on
//! the real file. Moved here from `no_telemetry.rs` (which is over the 600 line cap) with the planted cases of #1847 and
//! #1848, and the pins that kill the mutants #1848 lists (M5, M7, M14, M16, M18, M21, M25).

use super::allowed::net_problems;
use super::programs::command_problems;
use super::{
    NETWORK, TEST_ONLY_LOOPBACK_SERVERS, client_feature_problems, corpus, feature_bodies,
    feature_bodies_of, installer_url_problems, jev_http_problems, listed_and_test_only,
    network_crates_in, pipes_a_download_into_a_shell, repo, tree_crates,
};

/// The shipped features a client socket connect must stay out of, and the client connects with the features they are
/// judged among (none listed: every other feature).
const SHIPPED: &[&str] = &["default", "client", "cli"];
const CLIENT_FEATURES: &[(&str, &[&str])] = &[("client-socket", SHIPPED), ("client-http", &[])];

fn client_refused(toml: &str, feature: &str, names: &[&str]) -> bool {
    !client_feature_problems(&feature_bodies_of(toml), feature, names).is_empty()
}

/// `OK_MANIFEST` without the line that sets the feature `name`.
fn without(name: &str) -> String {
    let line = corpus::OK_MANIFEST
        .lines()
        .find(|l| l.starts_with(&format!("{name} =")))
        .unwrap();
    corpus::OK_MANIFEST.replace(&format!("{line}\n"), "")
}

/// Every name of the networking list is refused when it is in a tree, only the exact crate name counts, and the list
/// keeps every name of a fixed copy (#1848 M25).
#[test]
fn every_networking_crate_is_refused_in_a_planted_tree() {
    for n in corpus::MUST_CATCH_CRATES {
        assert!(NETWORK.contains(n), "{n} was dropped from NETWORK");
    }
    for n in NETWORK.iter().chain(corpus::MUST_CATCH_CRATES) {
        let tree = format!("klatch v0.2.0 (/x)\nserde v1.0.0\n{n} v1.0.0\nlibc v0.2.0\n");
        assert_eq!(network_crates_in(&tree_crates(&tree)), [*n], "{n}");
    }
    let clean = "klatch v0.2.0 (/x)\nserde v1.0.0\nhyperlocal-free v1.0.0\nnixpkg v0.1.0\n";
    assert!(network_crates_in(&tree_crates(clean)).is_empty());
}

/// An outbound HTTP client is a network capability, so no shipped feature may reach one (#871). The library has none since
/// the Jev client moved to the bench (#3262); the rule itself is exercised on planted manifests.
#[test]
fn the_optional_jev_http_transport_is_in_no_default_feature() {
    let problems: Vec<String> = SHIPPED
        .iter()
        .filter(|name| !feature_bodies().contains_key(**name))
        .map(|name| format!("no feature {name}"))
        .collect();
    assert!(problems.is_empty(), "{problems:?}");
    assert!(feature_bodies().values().all(|b| !b.contains("ureq")));
    assert!(jev_http_problems(&feature_bodies_of(corpus::OK_MANIFEST)).is_empty());
}

/// The Jev HTTP client turned on by a shipped feature directly, through another feature, or a shipped feature missing.
#[test]
fn a_planted_manifest_that_turns_the_jev_http_client_on_is_refused() {
    for template in corpus::TURNED_ON_THROUGH_ANOTHER_FEATURE {
        for f in ["jev-http", "dep:ureq"] {
            let toml = corpus::planted_manifest(template, f);
            assert!(
                !jev_http_problems(&feature_bodies_of(&toml)).is_empty(),
                "{toml}"
            );
        }
    }
    for name in SHIPPED {
        let toml = corpus::planted_manifest(&format!("{name} = [\"client\", \"jev-http\"]"), "");
        assert!(
            !jev_http_problems(&feature_bodies_of(&toml)).is_empty(),
            "{toml}"
        );
        let missing = without(name);
        assert!(
            !jev_http_problems(&feature_bodies_of(&missing)).is_empty(),
            "{missing}"
        );
    }
}

/// The feature checks refuse a planted manifest that turns a client connect on by default, or gives it more than the
/// client.
#[test]
fn a_planted_manifest_that_turns_a_client_connect_on_is_refused() {
    let ok = corpus::OK_MANIFEST;
    for (feature, names) in CLIENT_FEATURES {
        assert!(!client_refused(ok, feature, names), "{feature}");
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
            assert!(client_refused(&bad, feature, names), "{bad}");
        }
    }
    // the HTTP connect may be turned on by no other feature at all, not only the shipped ones
    assert!(client_refused(
        &format!("{ok}extra = [\"client-http\"]\n"),
        "client-http",
        &[]
    ));
    // a section header written any other way hides the section, and a quoted feature name cannot be followed: both refused
    for odd in [
        ok.replace("[features]", "[ features ] # the features"),
        format!("{ok}\"full\" = []\n"),
    ] {
        assert!(client_refused(&odd, "client-socket", SHIPPED), "{odd}");
        assert!(
            !jev_http_problems(&feature_bodies_of(&odd)).is_empty(),
            "{odd}"
        );
    }
    // the socket connect may be turned on by a feature that no shipped feature reaches
    assert!(!client_refused(
        &format!("{ok}full = [\"client-socket\"]\n"),
        "client-socket",
        SHIPPED
    ));
}

/// #1848: a client connect turned on by a feature that a shipped feature turns on, however deep and however written.
#[test]
fn a_client_connect_turned_on_through_another_feature_is_refused() {
    for (feature, names) in CLIENT_FEATURES {
        for template in corpus::TURNED_ON_THROUGH_ANOTHER_FEATURE {
            let toml = corpus::planted_manifest(template, feature);
            assert!(client_refused(&toml, feature, names), "{feature}: {toml}");
        }
    }
}

/// #1848 M5: a manifest that lacks one of the shipped features is refused, not read as one that turns nothing on.
#[test]
fn a_manifest_missing_a_shipped_feature_is_refused() {
    for name in SHIPPED {
        let toml = without(name);
        assert!(client_refused(&toml, "client-socket", SHIPPED), "{toml}");
    }
}

#[test]
fn the_installer_talks_only_to_github() {
    let script = std::fs::read_to_string(repo("install/install.sh")).unwrap();
    let problems = installer_url_problems(&script);
    assert!(problems.is_empty(), "{problems:?}");
}

/// The document and installer checks refuse planted lines, and accept the shapes the real installer uses.
#[test]
fn a_planted_piped_download_and_a_planted_installer_host_are_refused() {
    for line in corpus::PIPED_DOWNLOADS {
        assert!(pipes_a_download_into_a_shell(line), "{line}");
    }
    for line in corpus::NOT_PIPED_DOWNLOADS {
        assert!(!pipes_a_download_into_a_shell(line), "{line}");
    }
    let accepted: Vec<&&str> = corpus::BAD_INSTALLER_URLS
        .iter()
        .filter(|line| installer_url_problems(line).is_empty())
        .collect();
    assert!(accepted.is_empty(), "accepted: {accepted:#?}");
    for line in corpus::GOOD_INSTALLER_URLS {
        let problems = installer_url_problems(line);
        assert!(problems.is_empty(), "{line}: {problems:?}");
    }
}

/// #1848 M14: `std::os::unix::net` is allowed in the client's Unix socket file only, never in its HTTP file.
#[test]
fn the_unix_socket_module_is_allowed_only_in_the_client_socket_file() {
    let src = "use std::os::unix::net::SocketAddr;\n";
    assert!(net_problems("src/client/socket.rs", src, &|_| None).is_empty());
    for rel in [
        "src/client/http.rs",
        "src/client.rs",
        "src/x/src/client/socket.rs",
    ] {
        assert!(!net_problems(rel, src, &|_| None).is_empty(), "{rel}");
    }
}

/// #1848 M18: every socket type of a fixed list is a finding in a file with no allowance.
#[test]
fn every_socket_type_is_flagged_in_a_throwaway_source() {
    for name in corpus::MUST_CATCH_SOCKETS {
        let src = format!("fn f() {{ let s: Option<{name}> = None; }}\n");
        assert!(
            !net_problems("src/some/new_file.rs", &src, &|_| None).is_empty(),
            "{name}"
        );
    }
}

/// #1848 M16: only the client itself, `src/client.rs` by its exact path, may start a program chosen at run time; a file of
/// the same name in the fuzz crate or deeper in `src` may not.
#[test]
fn only_the_client_may_start_a_program_chosen_at_run_time() {
    let call = "fn f() { let c = Command::new(binary); }\n";
    assert!(command_problems("src/client.rs", call).is_empty());
    for rel in [
        "fuzz/src/client.rs",
        "src/x/src/client.rs",
        "src/myclient.rs",
        "src/client.rs.bak",
    ] {
        assert!(!command_problems(rel, call).is_empty(), "{rel}");
    }
}

/// #1888, #1896, #1897: in a file allowed to run `sh` only inside test items, a shipped `sh` after a `#[cfg(test)]` that
/// gates something else is refused (a match arm, a field, a raw identifier, a const generic parameter), and an `sh` inside
/// what the attribute does gate (a test item, arm, expression statement, `async` block) is accepted. Inside a
/// `macro_rules!` body a `#[cfg(test)]` gates nothing the scanner can read (its scope depends on the expansion), so
/// even `#[cfg(test)] $e.run(sh);` is refused there: the safe direction (#1904).
#[test]
fn a_shipped_sh_after_a_test_gate_that_hides_nothing_is_refused() {
    let file = "src/harness/process.rs";
    let sh = "Command::new(\"sh\")";
    for (what, src) in [
        (
            "arm",
            format!("fn f(x: u8) {{ match x {{ #[cfg(test)] 0 => (), _ => {{ {sh}; }} }} }}"),
        ),
        (
            "field",
            format!("fn f() {{ S {{ #[cfg(test)] a: 1, b: {{ {sh} }} }}; }}"),
        ),
        (
            "raw",
            format!("fn f() {{ S {{ #[cfg(test)] r#fn: 1, b: {{ {sh} }} }}; }}"),
        ),
        (
            "raw let arm",
            format!("fn f(x: u8) {{ match x {{ #[cfg(test)] r#let => 1, _ => {{ {sh}; 2 }} }} }}"),
        ),
        (
            "raw closure",
            format!("fn f() {{ g(|#[cfg(test)] r#fn: u8| {{ {sh}; }}); }}"),
        ),
        (
            "const generic",
            format!("fn run<#[cfg(test)] const N: usize>() {{ {sh}; }}"),
        ),
        (
            "impl const generic",
            format!("impl<#[cfg(test)] const N: usize> X {{ fn f() {{ {sh}; }} }}"),
        ),
        (
            "arm ending in if without a comma",
            format!(
                "fn f(x: i32) -> i32 {{ match x {{ #[cfg(test)] 1 => if x > 0 {{ 1 }} else {{ 2 }} _ => {{ {sh}; 3 }} }} }}"
            ),
        ),
        (
            "arm ending in else if without a comma",
            format!(
                "fn f(x: i32) -> i32 {{ match x {{ #[cfg(test)] 1 => if x > 0 {{ 1 }} else if x < 0 {{ 2 }} else {{ 3 }} 2 => {{ {sh}; 3 }} _ => 4 }} }}"
            ),
        ),
        (
            "arms ending in unsafe and a labelled block without a comma",
            format!(
                "fn f(x: i32) -> i32 {{ match x {{ 0 => 0, #[cfg(test)] 1 => unsafe {{ 1 }} #[cfg(test)] 2 => 'a: {{ break 'a 1; }} 3 => {{ {sh}; 3 }} _ => 4 }} }}"
            ),
        ),
        (
            "statement after a macro repetition",
            format!(
                "macro_rules! mk {{ ($($e:expr),*) => {{ fn f() {{ #[cfg(test)] $( drop($e); )* {sh}; }} }} }}"
            ),
        ),
        (
            "arm after a macro repetition",
            format!(
                "macro_rules! mk {{ ($($v:pat => $n:expr),*) => {{ fn g(x: i32) -> i32 {{ match x {{ #[cfg(test)] $( $v => $n, )* _ => {{ {sh} }} }} }} }} }}"
            ),
        ),
        (
            "statement after a block metavariable",
            format!("macro_rules! m {{ ($b:block) => {{ fn f() {{ #[cfg(test)] $b {sh}; }} }} }}"),
        ),
        (
            "statement after a stmt metavariable",
            format!("macro_rules! m {{ ($s:stmt) => {{ fn f() {{ #[cfg(test)] $s {sh}; }} }} }}"),
        ),
        (
            "statement after an item metavariable",
            format!("macro_rules! m {{ ($i:item) => {{ fn f() {{ #[cfg(test)] $i {sh}; }} }} }}"),
        ),
        (
            "statement after an expr metavariable",
            format!("macro_rules! m {{ ($e:expr) => {{ fn f() {{ #[cfg(test)] $e {sh}; }} }} }}"),
        ),
        (
            "statement after a tt metavariable",
            format!("macro_rules! m {{ ($t:tt) => {{ fn f() {{ #[cfg(test)] $t {sh}; }} }} }}"),
        ),
        (
            "arm after a block metavariable arm",
            format!(
                "macro_rules! m {{ ($b:block) => {{ fn f(x: u8) {{ match x {{ #[cfg(test)] 1 => $b _ => {{ {sh} }} }} }} }} }}"
            ),
        ),
        (
            "arm after a repetition with a separator",
            format!(
                "macro_rules! m {{ ($($p:literal => $e:expr),*) => {{ fn f(x: u8) {{ match x {{ #[cfg(test)] 0 => () $( , $p => {{ {sh} }} )* , _ => {{}} }} }} }} }}"
            ),
        ),
        (
            "statement after a repetition with a separator",
            format!(
                "macro_rules! m {{ ($($e:expr),*) => {{ fn f() {{ #[cfg(test)] drop(1) $( ; {sh} )* ; }} }} }}"
            ),
        ),
        (
            "let after a repetition with a separator",
            format!(
                "macro_rules! m {{ ($($e:expr),*) => {{ fn f() {{ #[cfg(test)] let _a = 1 $( ; let _b = {sh} )* ; }} }} }}"
            ),
        ),
        (
            "arm after a while arm built on a metavariable",
            format!(
                "macro_rules! m {{ ($b:block) => {{ fn f(x: u8) {{ match x {{ #[cfg(test)] 1 => while false $b 2 => {sh}, _ => {{}} }} }} }} }}"
            ),
        ),
        (
            "arm after a loop arm built on a metavariable",
            format!(
                "macro_rules! m {{ ($b:block) => {{ fn f(x: u8) {{ match x {{ #[cfg(test)] 1 => loop $b 2 => {sh}, _ => {{}} }} }} }} }}"
            ),
        ),
        (
            "arm after an if arm built on metavariables",
            format!(
                "macro_rules! m {{ ($b:block) => {{ fn f(x: u8) {{ match x {{ #[cfg(test)] 1 => if true $b else $b 2 => {sh}, _ => {{}} }} }} }} }}"
            ),
        ),
        (
            "statement after a metavariable and a path",
            format!(
                "macro_rules! m {{ ($b:block) => {{ fn f() {{ #[cfg(test)] $b ::std::mem::drop({sh}); }} }} }}"
            ),
        ),
        (
            "statement after a metavariable and a range",
            format!(
                "macro_rules! m {{ ($b:block) => {{ fn f() {{ #[cfg(test)] $b ..drop({sh}); }} }} }}"
            ),
        ),
        (
            "fn after a test fn whose body is a metavariable",
            format!(
                "macro_rules! m {{ ($b:block) => {{ #[cfg(test)] fn helper() $b }} }}\nfn shipped() {{ {sh}; }}"
            ),
        ),
        (
            "fn after a test fn with a metavariable return type and body",
            format!(
                "macro_rules! m {{ ($t:ty, $b:block) => {{ #[cfg(test)] fn helper() -> $t $b }} }}\nfn shipped() {{ {sh}; }}"
            ),
        ),
        (
            "method after a test method whose body is a metavariable",
            format!(
                "macro_rules! m {{ ($b:block) => {{ impl X {{ #[cfg(test)] fn helper() $b fn shipped() {{ {sh}; }} }} }} }}"
            ),
        ),
        (
            "statements after test loop, if and while on a metavariable",
            format!(
                "macro_rules! m {{ ($b:block) => {{ fn f() {{ #[cfg(test)] loop $b #[cfg(test)] if true $b #[cfg(test)] while false $b {sh}; }} }} }}"
            ),
        ),
        (
            "metavariable statement in a macro body",
            format!(
                "macro_rules! m {{ ($e:expr) => {{ fn f() {{ #[cfg(test)] $e.run({sh}); }} }} }}"
            ),
        ),
        (
            "crate path statement in a macro body",
            format!(
                "macro_rules! m {{ ($e:expr) => {{ fn f() {{ #[cfg(test)] $crate::g($e, {sh}); }} }} }}"
            ),
        ),
        (
            "test fn in a nested macro body",
            format!(
                "macro_rules! m {{ () => {{ macro_rules! n {{ ($e:expr) => {{ #[cfg(test)] fn g() {{ {sh}; }} }} }} }} }}"
            ),
        ),
        (
            "closure parameter",
            format!("fn f() {{ |#[cfg(test)] a: u8| {sh}; }}"),
        ),
    ] {
        assert!(!command_problems(file, &src).is_empty(), "{what}: {src}");
    }
    for (what, src) in [
        ("item", format!("#[cfg(test)] fn t() {{ {sh}; }}")),
        (
            "macro definition",
            format!("#[cfg(test)] macro_rules! m {{ ($e:expr) => {{ {sh}.run($e) }} }}"),
        ),
        (
            "mod with a macro definition",
            format!(
                "#[cfg(test)] mod t {{ macro_rules! m {{ ($e:expr) => {{ $e }} }} fn f() {{ {sh}; }} }}"
            ),
        ),
        (
            "arm",
            format!("fn f(x: u8) {{ match x {{ #[cfg(test)] 0 => {{ {sh}; }} _ => () }} }}"),
        ),
        (
            "expression statement",
            format!("fn f() {{ #[cfg(test)] {sh}.status().ok(); }}"),
        ),
        (
            "async block",
            format!("fn f() {{ #[cfg(test)] async {{ {sh}; }}; }}"),
        ),
        (
            "if else",
            format!("fn f() {{ #[cfg(test)] if a {{ g() }} else {{ {sh}; }} }}"),
        ),
    ] {
        assert!(command_problems(file, &src).is_empty(), "{what}: {src}");
    }
}

/// #1848 M21: a listed test-only file matches by its exact path, never as a suffix of a longer one.
#[test]
fn a_listed_file_is_matched_by_its_exact_path() {
    let declared = |_: &str| Some("#[cfg(test)]\nmod stream_tests;\n".to_string());
    assert!(listed_and_test_only(
        "src/client/http/stream_tests.rs",
        TEST_ONLY_LOOPBACK_SERVERS,
        &declared
    ));
    for rel in [
        "x/src/client/http/stream_tests.rs",
        "fuzz/src/client/http/stream_tests.rs",
        "src/a/src/client/http/stream_tests.rs",
    ] {
        assert!(
            !listed_and_test_only(rel, TEST_ONLY_LOOPBACK_SERVERS, &declared),
            "{rel}"
        );
    }
}

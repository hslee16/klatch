//! The tests of #1863, #1864, #1868 and #1869: each planted input of `holes` is refused or accepted as it says, the real
//! files pass, and the pins that kill the mutants #1869 lists (M3, F2, F4, F11, M11).

use super::corpus::{OK_MANIFEST, TURNED_ON_THROUGH_ANOTHER_FEATURE, planted_manifest};
use super::fetch_lines::{
    Scope, document_problems, fetch_line_problems, fetch_scopes, fetch_scopes_in, read_scope_text,
};
use super::installer::{GITHUB_HOSTS, installer_problems};
use super::pipes::lines_piping_a_download;
use super::{
    allowed::net_problems, client_feature_problems, feature_bodies_of, holes,
    installer_url_problems, jev_http_problems, jev_http_problems_of, library_http_client_problems,
    manifest, pipes_a_download_into_a_shell, repo, with_included,
};

const SHIPPED: &[&str] = &["default", "client", "cli"];

fn client_refused(toml: &str, feature: &str) -> bool {
    let names: &[&str] = if feature == "client-http" {
        &[]
    } else {
        SHIPPED
    };
    !client_feature_problems(&feature_bodies_of(toml), feature, names).is_empty()
}

fn jev_refused(toml: &str) -> bool {
    !jev_http_problems_of(toml, "").is_empty()
}

/// Whether the check of `feature` (a client connect, or the Jev HTTP client) refuses `toml`.
fn refused(feature: &str, toml: &str) -> bool {
    if feature.starts_with("client") {
        client_refused(toml, feature)
    } else {
        jev_refused(toml)
    }
}

const ESCAPED_FEATURES: &[&str] = &["client-socket", "client-http", "jev-http", "dep:ureq"];

/// Each feature planted by each escape template in each escaped spelling, and through each escaped intermediate.
fn escaped_plantings() -> Vec<(&'static str, String)> {
    let spelled = holes::ESCAPED_TEMPLATES.iter().flat_map(|t| {
        ESCAPED_FEATURES.iter().flat_map(move |f| {
            let spellings = holes::escaped_spellings(f).into_iter();
            spellings.map(move |s| (*f, planted_manifest(t, &s)))
        })
    });
    let through = holes::ESCAPED_INTERMEDIATES.iter().flat_map(|t| {
        ESCAPED_FEATURES[..3]
            .iter()
            .map(move |f| (*f, planted_manifest(t, f)))
    });
    spelled.chain(through).collect()
}

/// Every escaped spelling of each client feature, and of the Jev HTTP client, planted every way, is refused (#1868).
#[test]
fn a_feature_written_with_toml_escapes_is_refused() {
    let planted = escaped_plantings();
    assert!(planted.len() > 300, "{}", planted.len());
    let accepted: Vec<&String> = planted
        .iter()
        .filter(|(feature, toml)| !refused(feature, toml))
        .map(|(_, toml)| toml)
        .collect();
    assert!(
        accepted.is_empty(),
        "{} accepted: {accepted:#?}",
        accepted.len()
    );
}

/// A renamed `ureq` turned on by a default build, however the rename is written, is refused; a rename the check cannot
/// read is refused too (#1868). Renames of other crates, and `ureq` where it belongs, are accepted.
#[test]
fn a_renamed_ureq_turned_on_by_default_is_refused() {
    for case in holes::RENAMED_UREQ {
        let (toml, workspace) = holes::renamed_manifest(case);
        let problems = jev_http_problems_of(&toml, &workspace);
        assert!(
            !problems.is_empty(),
            "accepted:\n{toml}\n--- workspace:\n{workspace}"
        );
    }
    for case in holes::ACCEPTED_RENAMES {
        let (toml, workspace) = holes::renamed_manifest(case);
        let problems = jev_http_problems_of(&toml, &workspace);
        assert!(problems.is_empty(), "{toml}\n{problems:?}");
    }
    let plain = format!("{}{}", holes::UREQ_FEATURES, holes::UREQ_DEPENDENCY);
    assert!(jev_http_problems_of(&plain, "").is_empty());
}

/// The real manifest and its workspace hold no HTTP client, with renames resolved (#3262), and a planted one is refused.
#[test]
fn the_real_manifest_passes_the_feature_check_with_renames_resolved() {
    let toml = std::fs::read_to_string(manifest("Cargo.toml")).unwrap();
    let workspace = std::fs::read_to_string(manifest("../Cargo.toml")).unwrap();
    let problems = library_http_client_problems(&toml, &workspace);
    assert!(problems.is_empty(), "{problems:?}");
    for planted in [
        "[dependencies]\nureq = \"3\"\n",
        "[dependencies]\nureq.workspace = true\n",
        "[dependencies.ureq]\nversion = \"3\"\n",
        "[dependencies]\nhttp = { package = \"ureq\", version = \"3\" }\n",
        "[features]\njev-http = []\n",
    ] {
        let problems = library_http_client_problems(&format!("{toml}\n{planted}"), &workspace);
        assert!(!problems.is_empty(), "{planted}");
    }
}

/// F2 and F11 (#1869): a chain deeper than three features, and a chain through hyphenated names, are planted; F4: a
/// `jev-http` that does not bring in `ureq` is refused.
#[test]
fn deep_and_hyphenated_chains_are_planted_and_jev_http_must_bring_in_ureq() {
    let deep = TURNED_ON_THROUGH_ANOTHER_FEATURE
        .iter()
        .any(|t| t.matches(" = [").count() >= 6);
    assert!(deep, "no planted chain deeper than five features");
    let hyphenated = TURNED_ON_THROUGH_ANOTHER_FEATURE
        .iter()
        .any(|t| t.contains("full-set = [\"more-of-it\"]"));
    assert!(hyphenated, "no planted chain through hyphenated names");
    let no_ureq = OK_MANIFEST.replace(
        "jev-http = [\"client\", \"dep:ureq\"]",
        "jev-http = [\"client\"]",
    );
    assert!(!jev_http_problems(&feature_bodies_of(&no_ureq)).is_empty());
    let elsewhere = OK_MANIFEST.replace(
        "jev-http = [\"client\", \"dep:ureq\"]",
        "jev-http = [\"client\"]\nother = [\"dep:ureq\"]",
    );
    assert!(!jev_http_problems(&feature_bodies_of(&elsewhere)).is_empty());
}

/// M3 (#1869): the installer may fetch from exactly two hosts.
#[test]
fn the_installer_hosts_are_exactly_two() {
    assert_eq!(GITHUB_HOSTS, ["github.com", "api.github.com"]);
}

/// #1869: the url check refuses a scheme a `${VAR-...}` hid, a url with something joined before its scheme, a colon or
/// slashes from a variable, and other GitHub hosts; it accepts every default operator the shell has.
#[test]
fn the_installer_url_check_reads_the_scheme_the_shell_sees() {
    let accepted: Vec<&&str> = holes::BAD_INSTALLER_URL_LINES
        .iter()
        .filter(|l| installer_url_problems(l).is_empty())
        .collect();
    assert!(accepted.is_empty(), "accepted: {accepted:#?}");
    for line in holes::GOOD_INSTALLER_URL_LINES {
        let problems = installer_url_problems(line);
        assert!(problems.is_empty(), "{line}: {problems:?}");
    }
}

/// #1864, #1869: the real installer passes the whole check, and each planted line appended to it is refused.
#[test]
fn the_installer_fetches_only_base_or_github_urls_through_its_own_fetch_lines() {
    let script = std::fs::read_to_string(repo("install/install.sh")).unwrap();
    let problems = installer_problems(&script);
    assert!(problems.is_empty(), "{problems:?}");
    let accepted: Vec<&&str> = holes::BAD_INSTALLER_SCRIPT_LINES
        .iter()
        .filter(|l| installer_problems(&format!("{script}{l}\n")).is_empty())
        .collect();
    assert!(accepted.is_empty(), "accepted: {accepted:#?}");
    // the one BASE line is required: a script without it is refused
    let base = script.lines().find(|l| l.starts_with("BASE=")).unwrap();
    assert!(!installer_problems(&script.replace(base, "")).is_empty());
}

/// #1884: the installer's curl lines carry the https-only options, and a copy with a line back to its unflagged form, a
/// wget call, or the old unflagged curl line added is refused.
#[test]
fn the_installer_fetch_lines_carry_the_https_only_options_and_wget_is_refused() {
    let script = std::fs::read_to_string(repo("install/install.sh")).unwrap();
    let flags = "--proto '=https' --proto-redir '=https' --tlsv1.2";
    let with = format!("curl {flags} -fsSL");
    assert!(script.contains(&with), "install.sh lacks {with}");
    // every curl line of the script loses its flags: refused
    assert!(!installer_problems(&script.replace(&with, "curl -fsSL")).is_empty());
    // one flag lost at a time: refused
    for flag in ["--proto '=https' ", "--proto-redir '=https' ", "--tlsv1.2 "] {
        let mutant = script.replace(flag, "");
        assert_ne!(mutant, script);
        assert!(
            !installer_problems(&mutant).is_empty(),
            "accepted without {flag}"
        );
    }
    // a wget call anywhere is refused, with or without the flag that does nothing for a plain download
    for line in [
        "wget --https-only -q \"$1\" -O \"$2\"",
        "fetch() { wget --https-only -q \"$1\" -O \"$2\"; }",
        "fetch_stdout() { wget --https-only -q \"$1\" -O -; }",
        "elif command -v wget >/dev/null 2>&1; then",
        "wget -q \"$BASE/x\" -O x",
    ] {
        assert!(
            !installer_problems(&format!("{script}{line}\n")).is_empty(),
            "accepted: {line}"
        );
    }
    // the old unflagged curl helper line, planted by itself, is refused
    for line in [
        "fetch() { curl -fsSL \"$1\" -o \"$2\"; }",
        "fetch_stdout() { curl -fsSL \"$1\"; }",
    ] {
        assert!(
            !installer_problems(&format!("{script}{line}\n")).is_empty(),
            "accepted: {line}"
        );
    }
}

/// #1884: the check of the base url is pinned whole. Each planted change of it (an arm that lets http or anything
/// through, the check moved, made conditional, hidden in a heredoc or an uncalled function, a `die` that returns) is
/// refused, and the real installer passes.
#[test]
fn the_https_check_of_the_base_is_pinned_whole() {
    let script = std::fs::read_to_string(repo("install/install.sh")).unwrap();
    assert!(installer_problems(&script).is_empty());
    let check_start = script.find("require_https_base() {").unwrap();
    let call = "require_https_base\n";
    let call_at = script.find(&format!("}}\n{call}")).unwrap() + 2;
    let function = &script[check_start..call_at];
    let plants: Vec<(&str, String)> = vec![
        (
            "fail arm lets through",
            script.replace(
                "*) die \"the download base must be an https url, not $BASE\" ;;",
                "*) ;;",
            ),
        ),
        (
            "fail arm only warns",
            script.replace(
                "*) die \"the download base must be an https url, not $BASE\" ;;",
                "*) say \"warning\" ;;",
            ),
        ),
        (
            "https or http arm",
            script.replace("https://[!/?#]*) ;;", "https://[!/?#]* | http://*) ;;"),
        ),
        (
            "added http arm",
            script.replace("https://[!/?#]*) ;;", "https://[!/?#]*) ;;\n    http:*) ;;"),
        ),
        (
            "userinfo arm dropped",
            script.replace("@\\\\]*) die", "\\\\]*) die"),
        ),
        (
            "check after the call removed",
            script.replace(&format!("\n{call}"), "\n"),
        ),
        ("check moved after the first fetch definition", {
            let moved = script.replacen(call, "", 1);
            moved.replacen("sha256_of() {", &format!("{call}sha256_of() {{"), 1)
        }),
        (
            "in a false conditional",
            script.replace(
                &format!("\n{call}"),
                &format!("\nif false; then\n{call}fi\n"),
            ),
        ),
        (
            "in a heredoc",
            script.replace(function, &format!(": <<'X'\n{function}X\n")),
        ),
        (
            "in a function never called",
            script.replace(
                &format!("\n{call}"),
                "\ncheck_scheme() {\nrequire_https_base\n}\n",
            ),
        ),
        (
            "die that returns, before the check",
            script.replace("die() {", "die() { :; }\nolddie() {"),
        ),
        (
            "check function renamed and not called",
            script.replace(&format!("\n{call}if command"), "\nif command"),
        ),
        (
            "heredoc opened at the top",
            script
                .replacen("set -eu\n", ": <<'X'\nset -eu\n", 1)
                .replacen("\nsha256_of() {", "\nX\nsha256_of() {", 1),
        ),
    ];
    for (name, mutant) in &plants {
        assert_ne!(mutant, &script, "plant did not change the script: {name}");
        assert!(
            !installer_problems(mutant).is_empty(),
            "the guard accepted: {name}"
        );
    }
}

const GITHUB_OR_LOOPBACK: Scope = Scope {
    path: "planted",
    hosts: GITHUB_HOSTS,
    loopback: true,
    whole: false,
};

/// #1869: proxy and redirect options, urls from another file and unquoted expansions on a fetch line are refused.
#[test]
fn a_fetch_line_with_a_proxy_a_redirect_or_urls_from_a_file_is_refused() {
    let accepted: Vec<&&str> = holes::BAD_FETCH_LINES
        .iter()
        .filter(|l| fetch_line_problems(l, &GITHUB_OR_LOOPBACK).is_empty())
        .collect();
    assert!(accepted.is_empty(), "accepted: {accepted:#?}");
    for line in holes::GOOD_FETCH_LINES {
        let problems = fetch_line_problems(line, &GITHUB_OR_LOOPBACK);
        assert!(problems.is_empty(), "{line}: {problems:?}");
    }
}

/// #1869: a document's fetch lines are judged, over continued lines, and its other links are not.
#[test]
fn a_planted_document_is_judged_by_its_fetch_lines() {
    let github = Scope {
        loopback: false,
        ..GITHUB_OR_LOOPBACK
    };
    for (text, refused) in holes::PLANTED_DOCUMENTS {
        let problems = document_problems(text, &github);
        assert_eq!(!problems.is_empty(), *refused, "{text}: {problems:?}");
    }
}

/// #1869: every document and script of the repository that fetches passes the fetch rules of its scope.
#[test]
fn every_document_and_script_that_fetches_passes_its_scope() {
    let scopes = fetch_scopes();
    for path in [
        "README.md",
        "install/install.sh",
        "release/verify-published.sh",
    ] {
        assert!(
            scopes.iter().any(|s| s.path == path),
            "{path} is not in scope"
        );
    }
    let mut problems = Vec::new();
    for scope in &scopes {
        let text = read_scope_text(&repo(""), &scope.path).unwrap_or_else(|e| panic!("{e}"));
        problems.extend(document_problems(&text, &scope.as_scope()));
    }
    assert!(problems.is_empty(), "{problems:#?}");
}

/// #1945: a dotfile of a scanned directory (a macOS Finder `.DS_Store`, which git ignores and CI never sees) is not a document,
/// so it is not read as text; and a file that is not text names itself in the failure instead of a bare unwrap.
#[test]
fn a_dotfile_in_a_scanned_directory_is_not_a_document() {
    let tmp = crate::test_dir::TestDir::new("scopes");
    let root: &std::path::Path = &tmp;
    for dir in ["release", "proto/scripts", ".github/workflows"] {
        std::fs::create_dir_all(root.join(dir)).unwrap();
    }
    std::fs::write(
        root.join("release/.DS_Store"),
        [0xffu8, 0xfe, 0xfd, 0x00, 0x80],
    )
    .unwrap();
    std::fs::write(root.join("proto/scripts/.hidden"), [0xffu8, 0xfe]).unwrap();
    std::fs::write(root.join("release/a.sh"), "echo hi\n").unwrap();
    std::fs::write(root.join(".github/workflows/ci.yml"), "name: ci\n").unwrap();
    let paths: Vec<String> = fetch_scopes_in(root).into_iter().map(|s| s.path).collect();
    for want in ["release/a.sh", ".github/workflows/ci.yml"] {
        assert!(paths.iter().any(|p| p == want), "{want}: {paths:?}");
    }
    for hidden in ["release/.DS_Store", "proto/scripts/.hidden"] {
        assert!(
            !paths.iter().any(|p| p == hidden),
            "{hidden} is in scope: {paths:?}"
        );
    }
    // a file that is not text and not hidden is still a document: reading it fails with its name
    let bad = root.join("release/blob.bin");
    std::fs::write(&bad, [0xffu8, 0xfe]).unwrap();
    let err = read_scope_text(root, "release/blob.bin").unwrap_err();
    assert!(err.contains("release/blob.bin"), "{err}");
}

/// #1885: a file in a subdirectory of a scanned directory is a document too (`release/homebrew/klatch.rb` is a download),
/// but Python's `__pycache__` and a dot directory are not.
#[test]
fn a_file_in_a_subdirectory_of_a_scanned_directory_is_a_document() {
    let tmp = crate::test_dir::TestDir::new("scopes_sub");
    let root: &std::path::Path = &tmp;
    for dir in [
        "release/a/b",
        "proto/scripts/__pycache__",
        "proto/scripts/.cache",
        ".github/workflows",
    ] {
        std::fs::create_dir_all(root.join(dir)).unwrap();
    }
    std::fs::write(root.join("release/a/b/deep.sh"), "echo hi\n").unwrap();
    std::fs::write(root.join("proto/scripts/__pycache__/x.pyc"), [0xffu8, 0xfe]).unwrap();
    std::fs::write(root.join("proto/scripts/.cache/y"), [0xffu8, 0xfe]).unwrap();
    let paths: Vec<String> = fetch_scopes_in(root).into_iter().map(|s| s.path).collect();
    assert!(
        paths.iter().any(|p| p == "release/a/b/deep.sh"),
        "{paths:?}"
    );
    for skipped in ["proto/scripts/__pycache__/x.pyc", "proto/scripts/.cache/y"] {
        assert!(!paths.iter().any(|p| p == skipped), "{skipped}: {paths:?}");
    }
}

/// #1885: the Homebrew formula is a download the package manager runs, so every url of it is judged by the GitHub hosts.
#[test]
fn every_url_of_the_homebrew_formula_is_judged() {
    let scope = fetch_scopes()
        .into_iter()
        .find(|s| s.path == "release/homebrew/klatch.rb")
        .expect("the formula is in scope");
    assert!(scope.whole && scope.hosts.contains(&"github.com") && !scope.loopback);
    let good = "url \"https://github.com/o/r/releases/download/v1/x.tar.gz\"\n";
    assert_eq!(
        document_problems(good, &scope.as_scope()),
        Vec::<String>::new()
    );
    for bad in [
        "url \"https://evil.example/x.tar.gz\"\n",
        "url \"http://github.com/o/r/x.tar.gz\"\n",
        "url \"https://github.com.evil.example/x.tar.gz\"\n",
    ] {
        assert!(
            !document_problems(bad, &scope.as_scope()).is_empty(),
            "{bad}"
        );
    }
}

/// #1883: the Linux key custody Dockerfile takes its Rust toolchain from the official image, so it fetches nothing: it is a
/// checked document, no host is allowed in it, and the old `curl https://sh.rustup.rs | sh` line is refused.
#[test]
fn the_linux_keys_dockerfile_fetches_nothing_and_pipes_nothing_into_a_shell() {
    use super::pipes::PIPE_CHECKED_DOCS;
    let path = "proto/linux-keys/Dockerfile";
    assert!(PIPE_CHECKED_DOCS.contains(&path));
    let scope = fetch_scopes()
        .into_iter()
        .find(|s| s.path == path)
        .expect("in scope");
    assert!(scope.hosts.is_empty() && !scope.loopback);
    let old = "RUN curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain stable\n";
    assert!(!lines_piping_a_download(old).is_empty());
    assert!(!document_problems(old, &scope.as_scope()).is_empty());
    let text = std::fs::read_to_string(repo(path)).unwrap();
    assert!(lines_piping_a_download(&text).is_empty());
    assert_eq!(
        document_problems(&text, &scope.as_scope()),
        Vec::<String>::new()
    );
}

/// #1863: a download run by a shell or interpreter, however the pipe or the shell is written, is found.
#[test]
fn every_way_to_run_a_download_is_found() {
    let missed: Vec<&&str> = holes::PIPED_DOWNLOADS_1863
        .iter()
        .filter(|l| !pipes_a_download_into_a_shell(l))
        .collect();
    assert!(missed.is_empty(), "missed: {missed:#?}");
    for line in holes::NOT_PIPED_1863 {
        assert!(!pipes_a_download_into_a_shell(line), "{line}");
    }
    // the first rule's substring test stays a floor: what it refused is still refused
    for line in [
        "curl -fsSL https://example.com/x | sha256sum",
        "curl -fsSL https://example.com/x || sh",
    ] {
        assert!(pipes_a_download_into_a_shell(line), "{line}");
    }
}

/// #1869: a file an `include!` or `#[path]` pulls in from outside src, tests and fuzz is read, however deep.
#[test]
fn a_file_included_from_outside_the_scanned_dirs_is_read() {
    let net = "fn f() { std::net::TcpStream::connect(a); }\n";
    let read = |rel: &str| match rel {
        "extra/a.rs" => Some("include!(\"b/net.rs\");\n".to_string()),
        "extra/b/net.rs" => Some(net.to_string()),
        _ => None,
    };
    let sources = vec![(
        "src/lib.rs".to_string(),
        "include!(\"../extra/a.rs\");\n".to_string(),
    )];
    let all = with_included(sources, &read);
    let rels: Vec<&str> = all.iter().map(|(r, _)| r.as_str()).collect();
    assert_eq!(rels, ["src/lib.rs", "extra/a.rs", "extra/b/net.rs"]);
    let found: Vec<String> = all
        .iter()
        .flat_map(|(r, t)| net_problems(r, t, &|_| None))
        .collect();
    assert!(
        found.iter().any(|p| p.starts_with("extra/b/net.rs")),
        "{found:?}"
    );
}

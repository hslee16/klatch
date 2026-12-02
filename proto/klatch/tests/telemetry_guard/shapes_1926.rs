//! The pins of #1926 (review of #1922): the arm exemption of the installer's base check covers the first copy of the arm
//! text only, and the installer's own client lines name no wget fetcher.

use super::fetch_lines::{Scope, document_problems};
use super::installer::{GITHUB_HOSTS, HTTPS_ARM, installer_problems, installer_url_problems};
use super::repo;

fn script() -> String {
    std::fs::read_to_string(repo("install/install.sh")).unwrap()
}

/// A second copy of the arm text is a url pattern like any other and names a host that is not GitHub's: it is refused,
/// whether it stands alone or beside an http url. Reading the exemption as every copy would hide it.
#[test]
fn only_the_first_copy_of_the_arm_text_is_exempt() {
    let base = script();
    assert!(
        installer_url_problems(&base).is_empty(),
        "{:?}",
        installer_url_problems(&base)
    );
    for tail in [
        format!("\n{HTTPS_ARM}\n"),
        format!("\nx=http://evil.example/a; {HTTPS_ARM}\n"),
        format!("\ncase $u in {HTTPS_ARM}\n"),
    ] {
        let text = format!("{base}{tail}");
        assert!(
            !installer_url_problems(&text).is_empty(),
            "url scan accepts: {tail}"
        );
        assert!(
            !installer_problems(&text).is_empty(),
            "installer rules accept: {tail}"
        );
        let scope = Scope {
            path: "install/install.sh",
            hosts: GITHUB_HOSTS,
            loopback: false,
            whole: true,
        };
        assert!(
            !document_problems(&text, &scope).is_empty(),
            "document rules accept: {tail}"
        );
    }
}

/// A script with a wget fetch helper added is refused, whatever it follows.
#[test]
fn a_wget_fetch_line_added_to_the_installer_is_refused() {
    let base = script();
    for line in [
        "fetch() { wget --https-only -qO \"$2\" \"$1\"; }",
        "fetch_stdout() { wget --https-only -qO- \"$1\"; }",
        "if command -v wget >/dev/null 2>&1; then",
    ] {
        assert!(
            !installer_problems(&format!("{base}{line}\n")).is_empty(),
            "accepted: {line}"
        );
    }
}

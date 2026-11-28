//! The real binary's parse errors are escaped and keep clap's exit codes (#1797).
mod common;

use common::*;

#[test]
fn a_hostile_flag_value_is_escaped_and_the_exit_code_is_clap_s() {
    let h = Home::new();
    let out = h.run(
        "alice",
        &["wait", "--timeout", "\u{202e}\u{200b}x\u{9b}2J", "lobby"],
    );
    assert_eq!(out.status.code(), Some(2));
    let err = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(err.contains("\\u{202e}\\u{200b}x\\u{9b}2J"), "{err:?}");
    assert!(
        !err.contains('\u{202e}') && !err.contains('\u{200b}'),
        "{err:?}"
    );
    assert!(
        err.contains("For more information, try '--help'."),
        "{err:?}"
    );
}

#[test]
fn a_plain_parse_error_reads_as_before() {
    let h = Home::new();
    let out = h.run("alice", &["wait", "--timeout", "abc", "lobby"]);
    assert_eq!(out.status.code(), Some(2));
    let err = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(
        err.starts_with(
            "error: invalid value 'abc' for '--timeout <TIMEOUT>': invalid digit found in string\n"
        ),
        "{err:?}"
    );
    let out = h.run("alice", &["frobnicate"]);
    assert_eq!(out.status.code(), Some(2));
    let err = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(
        err.contains("unrecognized subcommand 'frobnicate'"),
        "{err:?}"
    );
    assert!(err.contains("Usage: klatch [OPTIONS] <COMMAND>"), "{err:?}");
}

#[test]
fn help_and_version_are_clap_s_own_output_on_stdout() {
    let h = Home::new();
    let out = h.run("alice", &["--help"]);
    assert_eq!(out.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&out.stdout).contains("Usage: klatch"));
    let out = h.run("alice", &["--version"]);
    assert_eq!(out.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&out.stdout).starts_with("klatch "));
}

//! `klatch admin scrub-add NAME` never takes the scrub term as a command-line argument (#2269). A scrub term is private
//! text the operator wants refused (a customer name, a codename): the list is called the private terms, and `scrub-list`
//! is held to the terminal like any command that prints stored text. A command line is readable by every local user with
//! `ps` and stays in shell history, so the term comes from the terminal (hidden) or from one line of standard input, and
//! the old argument form is refused without echoing what was given.
mod common;

use common::admin::*;
use common::pty::*;
use common::*;

const TERM: &str = "quokka-zq7731 internal codename";

/// The rules `scrub-list` shows, as a person at a terminal sees them.
fn listed(h: &Home) -> String {
    let r = h.admin(&["scrub-list"], &[]);
    assert!(r.ok(), "{}", r.text);
    r.text
}

#[test]
fn a_term_given_as_an_argument_is_refused_and_never_echoed() {
    let h = Home::new();
    h.set_passphrase();
    for args in [
        owned(&["scrub-add", "n", "quokka-zq7731"]),
        owned(&["scrub-add", "n", "quokka-zq7731", "internal", "codename"]),
        owned(&["scrub-add", "--", "n", "quokka-zq7731"]),
    ] {
        let r = run_on_pty(klatch_in(&h, &args), &[PASS]);
        assert!(!r.ok(), "{args:?} was accepted:\n{}", r.text);
        assert_has(&r.text, &["standard input"]);
        assert!(
            !r.text.contains("quokka-zq7731"),
            "{args:?} echoed the term:\n{}",
            r.text
        );
    }
    // nothing was done
    assert!(!listed(&h).contains("quokka"), "a rule was added");
}

#[test]
fn the_term_on_standard_input_works_and_is_not_echoed() {
    let h = Home::new();
    h.set_passphrase();
    let r = run_on_pty_piped(admin_cmd(&h, &["scrub-add", "n"]), &[PASS], TERM);
    assert!(r.ok(), "{}", r.text);
    assert!(!r.text.contains("quokka-zq7731"), "{}", r.text);
    assert!(listed(&h).contains(TERM), "the rule is not listed");
}

#[test]
fn the_term_typed_at_the_terminal_works_and_is_not_shown() {
    let h = Home::new();
    let r = h.admin(&["scrub-add", "n"], &[TERM]);
    assert!(r.ok(), "{}", r.text);
    assert!(!r.text.contains("quokka-zq7731"), "{}", r.text);
    assert!(listed(&h).contains(TERM), "the rule is not listed");
}

#[test]
fn no_term_on_standard_input_says_how_to_give_it_and_adds_nothing() {
    let h = Home::new();
    h.set_passphrase();
    let r = run_on_pty_piped(admin_cmd(&h, &["scrub-add", "n"]), &[PASS], "");
    assert!(!r.ok(), "{}", r.text);
    assert_has(&r.text, &["scrub term"]);
    assert!(!listed(&h).contains("n\t"), "a rule was added");
}

#[test]
fn a_term_that_runs_past_the_line_limit_is_refused_without_being_kept() {
    let h = Home::new();
    h.set_passphrase();
    let long = "z".repeat(5000);
    let r = run_on_pty_piped(admin_cmd(&h, &["scrub-add", "n"]), &[PASS], &long);
    assert!(!r.ok(), "{}", r.text);
    assert!(!r.text.contains("zzzzzz"), "{}", r.text);
    assert!(!listed(&h).contains("zzzz"), "a rule was added");
}

/// A term that cannot be read is refused as a scrub term, not as a "wrong passphrase" (#2570), and what was read is not
/// printed. The refusal comes after the passphrase was accepted.
fn assert_refused_as_a_term(h: &Home, r: &PtyRun, piece: &str) {
    assert!(!r.ok(), "{}", r.text);
    assert_has(&r.text, &["the scrub term", "nothing was changed"]);
    assert!(!r.text.contains("wrong passphrase"), "{}", r.text);
    assert!(!r.text.contains(piece), "echoed the term:\n{}", r.text);
    assert!(!listed(h).contains(piece), "a rule was added");
}

/// A term whose last byte is not UTF-8.
const NOT_UTF8: &[u8] = b"quokka-zq7731 \xff";

#[test]
fn a_term_on_standard_input_that_is_not_utf8_is_refused_as_a_scrub_term() {
    let h = Home::new();
    h.set_passphrase();
    let r = run_on_pty_piped_bytes(admin_cmd(&h, &["scrub-add", "n"]), &[PASS], NOT_UTF8);
    assert_refused_as_a_term(&h, &r, "quokka");
}

#[test]
fn a_term_typed_at_the_terminal_that_is_not_utf8_is_refused_as_a_scrub_term() {
    let h = Home::new();
    h.set_passphrase();
    let r = run_on_pty_bytes(
        admin_cmd(&h, &["scrub-add", "n"]),
        &[PASS.as_bytes(), NOT_UTF8],
    );
    assert_refused_as_a_term(&h, &r, "quokka");
}

/// Linux only: macOS keeps at most 1024 bytes of a typed line, so an over-long one never reaches the reader there.
#[cfg(target_os = "linux")]
#[test]
fn a_term_typed_at_the_terminal_past_the_line_limit_is_refused_as_a_scrub_term() {
    let h = Home::new();
    h.set_passphrase();
    let long = "z".repeat(2000);
    let r = run_on_pty(admin_cmd(&h, &["scrub-add", "n"]), &[PASS, &long]);
    assert_refused_as_a_term(&h, &r, "zzzzzz");
}

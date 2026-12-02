//! Pins of the shell reader's branches (#2055): each case is a line whose verdict changes when one branch of
//! `shell.rs` is wrong (a keyword dropped, a span that never closes), found by applying those one-line mutants.

use super::shell::lex;

/// `elif` starts a command like `then`, `do` and `else`: a `.` after it runs as one.
#[test]
fn a_dot_after_elif_is_a_command() {
    assert!(lex("if a; then b; elif . f; then c; fi").dot_command);
    assert!(!lex("if a; then b; elif x . f; then c; fi").dot_command);
}

/// `coproc` is a construct the reader does not model: the line stays one pipeline.
#[test]
fn coproc_keeps_the_line_whole() {
    assert_eq!(lex("coproc x; y").pipelines.len(), 1);
    assert_eq!(lex("x; y").pipelines.len(), 2);
}

/// `esac` closes the `case` it ends, so a `;` after it ends a pipeline and the line is not left open.
#[test]
fn esac_closes_a_case() {
    let lexed = lex("case x in a) b;; esac; c");
    assert!(!lexed.open);
    assert_eq!(lexed.pipelines.len(), 2);
}

/// A `$'..'` string closes at its quote, so the `;` after it splits the line.
#[test]
fn an_ansi_string_closes() {
    let lexed = lex("echo $'a b'; c");
    assert!(!lexed.open);
    assert_eq!(lexed.pipelines.len(), 2);
}

/// A backquoted command closes at its backquote, so the `;` after it splits the line.
#[test]
fn a_backquote_closes() {
    let lexed = lex("echo `a`; c");
    assert!(!lexed.open);
    assert_eq!(lexed.pipelines.len(), 2);
}

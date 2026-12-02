//! The holes the review of #1923 found in both versions of the scanner (#1929): valid Rust that echoes a raw caller
//! value into error text. Each shape in `FLAGGED` is refused; each in `NOT_FLAGGED` is not an echo.

use super::lex::tokenize;
use super::rules::is_plain;
use super::scan::raw_echoes;

/// Shapes that must give at least one raw echo.
const FLAGGED: &[(&str, &str)] = &[
    (
        "a cast to a static str in parentheses",
        "pub fn f(member: String) -> Error { Error::Invalid((member as &'static str).to_string()) }",
    ),
    (
        "a field of a deref in parentheses",
        "pub fn f(r: Req) -> Error { Error::Invalid((*r).member.to_string()) }",
    ),
    (
        "a let-bound name in parentheses",
        "pub fn f(m: String) -> Error { let why = m.to_string(); Error::Invalid((why)) }",
    ),
    (
        "a let-bound name in a block",
        "pub fn f(m: String) -> Error { let why = m.to_string(); Error::Invalid({ why }) }",
    ),
    (
        "a let-bound name in an if",
        "pub fn f(m: String, c: bool) -> Error { let why = m.to_string(); Error::Invalid(if c { why } else { \"x\".into() }) }",
    ),
    (
        "a let-bound name in a match",
        "pub fn f(m: String, c: u8) -> Error { let why = m.to_string(); Error::Invalid(match c { 0 => why, _ => \"x\".into() }) }",
    ),
    (
        "a let-bound name in a block inside an if",
        "pub fn f(m: String, c: bool) -> Error { let why = m.to_string(); Error::Invalid(if c { { (why) } } else { \"x\".into() }) }",
    ),
    (
        "a moved parameter in parentheses",
        "pub fn f(m: String) -> Error { Error::Invalid((m)) }",
    ),
    (
        "a moved parameter in a block in parentheses",
        "pub fn f(m: String) -> Error { Error::Invalid(({ m })) }",
    ),
    (
        "a block that rebinds the name and clones it",
        "pub fn f(m: String) -> Error { Error::Invalid({ let why = m; why }.clone()) }",
    ),
];

/// Shapes that are not echoes.
const NOT_FLAGGED: &[(&str, &str)] = &[
    (
        "a let-bound literal in parentheses",
        "fn f() -> Error { let why = \"fixed\"; Error::Invalid((why)) }",
    ),
    (
        "a let-bound literal in an if",
        "fn f(c: bool) -> Error { let why = \"fixed\".to_string(); Error::Invalid(if c { why } else { \"x\".into() }) }",
    ),
    (
        "a deref and a method, not a field",
        "pub fn f(v: Vec<u8>) -> Error { Error::Busy((*v).len().to_string()) }",
    ),
    (
        "a literal in parentheses",
        "fn f() -> Error { Error::Invalid((\"fixed\").to_string()) }",
    ),
    (
        "a let-bound literal in a block",
        "fn f() -> Error { let why = \"fixed\"; Error::Invalid({ why }.to_string()) }",
    ),
];

#[test]
fn every_hole_of_1929_that_is_read_is_flagged() {
    let missed: Vec<&str> = FLAGGED
        .iter()
        .filter(|(_, src)| raw_echoes("x.rs", src).is_empty())
        .map(|(what, _)| *what)
        .collect();
    assert!(missed.is_empty(), "not flagged: {missed:#?}");
}

#[test]
fn the_neighbours_of_those_holes_are_not_echoes() {
    for (what, src) in NOT_FLAGGED {
        assert!(
            raw_echoes("x.rs", src).is_empty(),
            "flagged: {what}: {:?}",
            raw_echoes("x.rs", src)
        );
    }
}

#[test]
fn a_constant_is_plain_only_as_a_bare_path() {
    // the path of a constant is plain; a field or a call whose last name is upper case is not (a mutant of `is_plain`
    // that read dots or parentheses as part of a path survived the review of #1923)
    assert!(is_plain(&tokenize("NAME")));
    assert!(is_plain(&tokenize("a::NAME")));
    assert!(!is_plain(&tokenize("req.NAME")));
    assert!(!is_plain(&tokenize("f(NAME)")));
    assert!(!is_plain(&tokenize("(NAME)")));
}

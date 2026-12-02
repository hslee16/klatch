//! Moved values (#1902, #1910): a raw value given to an error as it is, with no conversion. Each shape is refused; each
//! neighbour is not an echo.

use super::scan::raw_echoes;

/// Shapes that must give at least one raw echo.
const FLAGGED: &[(&str, &str)] = &[
    (
        "a Cow parameter of a public function",
        "pub fn f(m: Cow<str>) -> Error { Error::Invalid(m) }",
    ),
    (
        "a Box<str> parameter of a public function",
        "pub fn f(m: Box<str>) -> Error { Error::Invalid(m) }",
    ),
    (
        "an impl Into<String> parameter",
        "pub fn f(m: impl Into<String>) -> Error { Error::Invalid(m.into()) }",
    ),
    (
        "a moved tuple field",
        "fn f(x: X) -> Error { Error::Invalid(x.0) }",
    ),
    (
        "a let of a raw field",
        "fn f(req: Req) -> Error { let m = req.member; Error::Invalid(m) }",
    ),
    (
        "a moved value in a match arm of a sink argument",
        "fn f(r: Req, k: K) -> Error { Error::Invalid(match k { K::A => r.member, K::B => r.other }) }",
    ),
    (
        "a let that converts, given to a constructor",
        "fn f(member: &str) -> Error { let m = member.to_string(); Error::Invalid(m) }",
    ),
    (
        "a let that converts, given to a helper",
        "fn invalid(flag: bool, m: String) -> Error { Error::Invalid(m) }\nfn f(member: &str) -> Error { let m = member.to_string(); invalid(false, m) }",
    ),
    (
        "a helper that clones its parameter, given a converted let",
        "fn h(m: String) -> Error { Error::Invalid(m.clone()) }\nfn g(member: &str) -> Error { let m = member.to_owned(); h(m) }",
    ),
];

/// Neighbours that are not echoes.
const NOT_FLAGGED: &[(&str, &str)] = &[
    (
        "a Cow reference parameter",
        "pub fn f(m: &Cow<str>) -> Error { Error::Invalid(shown(m)) }",
    ),
    (
        "a Box of something that is not text",
        "pub fn f(m: Box<Req>) -> Error { Error::Invalid(m) }",
    ),
    (
        "a Cow parameter that is only measured",
        "pub fn f(m: Cow<str>) -> usize { m.len() }",
    ),
    (
        "a let of a field that is shown",
        "fn f(r: Req) -> Error { let m = r.member; Error::Invalid(shown(&m)) }",
    ),
    (
        "a let of a field in a format with shown",
        "fn f(r: Req) -> Error { let m = r.member; Error::Invalid(format!(\"bad {}\", shown(&m))) }",
    ),
    (
        "a match of literals",
        "fn f(k: K) -> Error { Error::Invalid(match k { K::A => \"a\", K::B => \"b\" }) }",
    ),
    (
        "a let of a field given to a non-sink",
        "fn f(r: Req) -> usize { let m = r.member; m.len() }",
    ),
];

#[test]
fn every_moved_value_shape_of_1902_and_1910_is_flagged() {
    let missed: Vec<&str> = FLAGGED
        .iter()
        .filter(|(_, src)| raw_echoes("x.rs", src).is_empty())
        .map(|(what, _)| *what)
        .collect();
    assert!(missed.is_empty(), "not flagged: {missed:#?}");
}

#[test]
fn the_neighbours_of_those_shapes_are_not_echoes() {
    for (what, src) in NOT_FLAGGED {
        assert!(
            raw_echoes("x.rs", src).is_empty(),
            "flagged: {what}: {:?}",
            raw_echoes("x.rs", src)
        );
    }
}

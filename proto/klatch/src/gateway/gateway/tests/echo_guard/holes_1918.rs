//! The holes left open by #1910 (#1918, #1919): valid Rust that echoes a raw caller value into error text. Each shape in
//! `FLAGGED` is refused; each in `NOT_FLAGGED` is not an echo.
//!
//! Still open (shapes the scanner does not read; each needs the value followed through a pattern, an alias or a
//! mutation, not a token shape): none known.

use super::scan::raw_echoes;

/// Shapes that must give at least one raw echo.
const FLAGGED: &[(&str, &str)] = &[
    (
        "a tuple pattern parameter",
        "pub fn f((a, _b): (String, String)) -> Error { Error::Invalid(a) }",
    ),
    (
        "a tuple pattern parameter whose other element is not text",
        "pub fn f((a, _n): (String, u32)) -> Error { Error::Invalid(a) }",
    ),
    (
        "a tuple pattern parameter whose text is the second element",
        "pub fn f((_n, a): (u32, String)) -> Error { Error::Invalid(a) }",
    ),
    (
        "a tuple pattern parameter with mut",
        "pub fn f((mut a, b): (String, String)) -> Error { a.push('x'); Error::Invalid(a) }",
    ),
    (
        "a constructor bound to a name",
        "pub fn f(member: String) -> Error { let e = Error::Invalid; e(member) }",
    ),
    (
        "a constructor bound to a name by a path",
        "pub fn f(member: String) -> Error { let make = crate::domain::Error::Invalid; make(member) }",
    ),
    (
        "a let that destructures a tuple of a field",
        "fn g(r: Req) -> Error { let (a, _b) = (r.member, 1); Error::Invalid(a) }",
    ),
    (
        "a let that destructures a tuple, second element",
        "fn g(r: Req) -> Error { let (_n, b) = (1, r.member); Error::Invalid(b) }",
    ),
    (
        "a let that destructures a tuple of a parameter",
        "pub fn g(member: String) -> Error { let (a, _b) = (member, 1); Error::Invalid(a) }",
    ),
    (
        "a match arm that rebinds the parameter",
        "pub fn f(member: String) -> Error { match member { m => Error::Invalid(m) } }",
    ),
    (
        "a match arm with mut that rebinds the parameter",
        "pub fn f(member: String) -> Error { match member { mut m => { m.push('x'); Error::Invalid(m) } } }",
    ),
    (
        "an if let that rebinds the parameter",
        "pub fn f(member: String) -> Error { if let Some(m) = Some(member) { Error::Invalid(m) } else { Error::Busy(String::new()) } }",
    ),
    (
        "an if let of an Ok that holds the parameter",
        "pub fn f(member: String) -> Error { if let Ok(m) = Ok(member) { Error::Invalid(m) } else { Error::Busy(String::new()) } }",
    ),
    (
        "an if let of the parameter itself",
        "pub fn f(member: String) -> Error { if let m = member { Error::Invalid(m) } else { Error::Busy(String::new()) } }",
    ),
    (
        "a struct pattern that takes the field",
        "pub fn f(r: PReq) -> Error { let PReq { member, .. } = r; Error::Invalid(member) }",
    ),
    (
        "a message built with write!",
        "fn f(member: &str) -> Error { let mut s = String::new(); write!(s, \"bad {member}\").ok(); Error::Invalid(s) }",
    ),
    (
        "a message built with writeln!",
        "fn f(member: &str) -> Error { let mut s = String::new(); writeln!(s, \"bad {member}\").ok(); Error::Invalid(s) }",
    ),
    (
        "a message built with +=",
        "fn f(member: &str) -> Error { let mut s = String::new(); s += member; Error::Invalid(s) }",
    ),
    (
        "a message built with += and a conversion",
        "fn f(member: &str) -> Error { let mut s = String::from(\"bad \"); s += &member.to_string(); Error::Invalid(s) }",
    ),
    (
        "a message built with extend",
        "fn f(member: &str) -> Error { let mut s = String::new(); s.extend(member.chars()); Error::Invalid(s) }",
    ),
    (
        "baseline: a String parameter of a public function",
        "pub fn f(member: String) -> Error { Error::Invalid(member) }",
    ),
    (
        "baseline: a moved parameter of a private helper, called with a field",
        "fn h(m: String) -> Error { Error::Invalid(m) }\nfn g(r: Req) -> Error { h(r.member) }",
    ),
    (
        "a private helper that moves its parameter, called with a field",
        "fn h(m: String) -> Error { Error::Busy(m) }\nfn g(r: Req) -> Error { h(r.member) }",
    ),
    (
        "a rebound String parameter",
        "pub fn f(member: String) -> Error { let member = member; Error::Invalid(member) }",
    ),
    (
        "a full path String parameter",
        "pub fn f(m: std::string::String) -> Error { Error::Invalid(m) }",
    ),
    (
        "a type alias for String",
        "type S = String;\npub fn f(m: S) -> Error { Error::Invalid(m) }",
    ),
    (
        "a tuple field",
        "fn f(r: Req) -> Error { Error::Invalid(r.pair.0) }",
    ),
    (
        "mem::take of a field",
        "fn f(r: &mut Req) -> Error { Error::Invalid(std::mem::take(&mut r.member)) }",
    ),
    (
        "a sink helper called as a method",
        "fn refuse(m: String) -> Error { Error::Invalid(m) }\nfn g(b: B, r: Req) -> Error { b.refuse(r.member) }",
    ),
];

/// Neighbours that are not echoes.
const NOT_FLAGGED: &[(&str, &str)] = &[
    (
        "a tuple pattern parameter that is not text",
        "pub fn f((a, _b): (u32, u32)) -> Error { Error::Invalid(label(a)) }",
    ),
    (
        "a tuple pattern parameter that is shown",
        "pub fn f((a, _b): (String, String)) -> Error { Error::Invalid(shown(&a)) }",
    ),
    (
        "a constructor bound to a name and given a literal",
        "pub fn f() -> Error { let e = Error::Invalid; e(\"fixed\".to_string()) }",
    ),
    (
        "a name bound to a path that is not a constructor",
        "pub fn f(member: String) -> Error { let e = other::build; e(member) }",
    ),
    (
        "a tuple let of a parameter that is not text",
        "pub fn g(count: u32) -> Error { let (a, _b) = (count, 1); Error::Invalid(a) }",
    ),
    (
        "a name bound to something that is not a constructor",
        "pub fn f(member: String) -> Error { let e = helper; e(shown(&member)) }",
    ),
    (
        "a let that destructures a tuple, the other element is the field",
        "fn g(r: Req) -> Error { let (a, _b) = (1, r.member); Error::Invalid(label(a)) }",
    ),
    (
        "a let that destructures a tuple of shown values",
        "fn g(r: Req) -> Error { let (a, _b) = (shown(&r.member), 1); Error::Invalid(a) }",
    ),
    (
        "a match arm of a shown value",
        "pub fn f(member: String) -> Error { match member { m => Error::Invalid(shown(&m)) } }",
    ),
    (
        "a match of a parameter that was rebound to a shown value",
        "pub fn f(member: String) -> Error { let member = shown(&member); match member { m => Error::Invalid(m) } }",
    ),
    (
        "an if let of something that is not a parameter",
        "pub fn f(member: String) -> Error { if let Some(m) = lookup() { Error::Invalid(m) } else { Error::Busy(String::new()) } }",
    ),
    (
        "a match of a parameter that is not text",
        "pub fn f(k: Kind) -> Error { match k { x => Error::Invalid(label(x)) } }",
    ),
    (
        "a struct pattern of a value that is not a parameter",
        "pub fn f() -> Error { let PReq { member, .. } = read(); Error::Invalid(shown(&member)) }",
    ),
    (
        "a byte counter that grows by a length",
        "fn f(chunk: &[u8], total: &mut usize) -> Error { *total += chunk.len(); Error::Invalid(shown(total)) }",
    ),
    (
        "a message built with write! of a shown value",
        "fn f(member: &str) -> Error { let mut s = String::new(); write!(s, \"bad {}\", shown(member)).ok(); Error::Invalid(s) }",
    ),
    (
        "a message built with += of a literal and a number",
        "fn f(count: usize) -> Error { let mut s = String::from(\"bad \"); s += \"count \"; s += &count.to_string(); Error::Invalid(s) }",
    ),
    (
        "a write! into a buffer no sink reads",
        "fn f(member: &str) -> usize { let mut s = String::new(); write!(s, \"{member}\").ok(); s.len() }",
    ),
    (
        "extend of a buffer no sink reads",
        "fn f(member: &str) -> usize { let mut s = String::new(); s.extend(member.chars()); s.len() }",
    ),
    (
        "a rebinding through shown",
        "pub fn f(member: String) -> Error { let member = shown(&member); Error::Invalid(member) }",
    ),
    (
        "a String alias that no sink reads",
        "type Id = String;\nfn f(id: Id) -> usize { id.len() }",
    ),
    (
        "a mem::take that is no sink argument",
        "fn f(r: &mut R) -> Vec<u8> { std::mem::take(&mut r.items) }",
    ),
    (
        "a helper called with a literal",
        "fn h(m: String) -> Error { Error::Invalid(m) }\nfn g() -> Error { h(\"fixed\".into()) }",
    ),
    (
        "a base error constructor passed a field of a non-text type is still the field rule's",
        "fn f(r: Req) -> Result<(), bool> { Err(r.flag) }",
    ),
];

#[test]
fn every_hole_of_1910_that_is_read_is_flagged() {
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

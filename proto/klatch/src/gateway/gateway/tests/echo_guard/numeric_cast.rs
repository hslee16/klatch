//! A cast to a numeric primitive cannot carry text, so `(n as u64).to_string()` is no echo of `n` (#2045). A cast to a
//! reference type still is.

use super::scan::raw_echoes;

const PRIMITIVES: &[&str] = &[
    "u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64", "i128", "isize", "f32",
    "f64", "bool", "char",
];

#[test]
fn a_cast_to_a_primitive_is_not_an_echo() {
    for ty in PRIMITIVES {
        for body in [
            format!("Error::Invalid((n as {ty}).to_string())"),
            format!("Error::Invalid(format!(\"bad {{}}\", n as {ty}))"),
            format!("Error::Invalid((req.n as {ty}).to_string())"),
        ] {
            let src = format!("pub fn f(n: String, req: Req) -> Error {{ {body} }}");
            assert!(
                raw_echoes("x.rs", &src).is_empty(),
                "flagged: {src}: {:?}",
                raw_echoes("x.rs", &src)
            );
        }
    }
}

#[test]
fn a_cast_to_a_reference_is_still_an_echo() {
    for src in [
        "pub fn f(member: String) -> Error { Error::Invalid((member as &'static str).to_string()) }",
        "pub fn f(member: String) -> Error { Error::Invalid((member as &str).to_string()) }",
        "pub fn f(r: Req) -> Error { Error::Invalid((r.member as &str).to_string()) }",
        "pub fn f(m: String) -> Error { Error::Invalid(format!(\"bad {}\", m as &str)) }",
    ] {
        assert!(!raw_echoes("x.rs", src).is_empty(), "not flagged: {src}");
    }
}

#[test]
fn a_cast_to_a_type_that_only_starts_like_a_primitive_is_still_an_echo() {
    for src in [
        "pub fn f(n: String) -> Error { Error::Invalid((n as u64x).to_string()) }",
        "pub fn f(n: String) -> Error { Error::Invalid((n as Text).to_string()) }",
    ] {
        assert!(!raw_echoes("x.rs", src).is_empty(), "not flagged: {src}");
    }
}

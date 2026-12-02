//! Two roots of a sink argument that hold a caller value in parentheses (#1929): a cast to a reference, and a field of a
//! deref.

use super::lex::Tok;
use super::rules::is_path_chain;
use super::tokens::close_of;

/// Whether the piece starts with a deref that a field is read from: `(*r).member`, not `(*r)` or `(*r).len()`.
/// A field is read as `r.member` is, and `to_string` of it is text as often as it is for that.
pub(super) fn derefs_a_field(piece: &[Tok]) -> bool {
    let close = close_of(piece, 0);
    piece.get(close + 1) == Some(&Tok::P('.'))
        && matches!(piece.get(close + 2), Some(Tok::Id(_)))
        && piece.get(close + 3) != Some(&Tok::P('('))
}

/// Whether the tokens are a path chain cast to a reference type: `member as &'static str`, `name as &str`. A cast to a
/// reference is never a number's, so it is read as the value it casts.
pub(super) fn is_reference_cast(t: &[Tok]) -> bool {
    t.iter()
        .position(|x| *x == Tok::Id("as".into()))
        .is_some_and(|at| is_path_chain(&t[..at]) && t.get(at + 1) == Some(&Tok::P('&')))
}

/// The primitive types a cast makes a number, a flag or a character: none of them can carry text (#2045).
const NON_TEXT_PRIMITIVES: &[&str] = &[
    "u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64", "i128", "isize", "f32",
    "f64", "bool", "char",
];

/// Whether the tokens are an expression cast to a primitive that cannot carry text: `n as u64`, `r.len as f64`. The
/// target must be that one type and nothing after it, so `n as u64x` is not read as one.
pub(super) fn is_numeric_cast(t: &[Tok]) -> bool {
    t.iter()
        .position(|x| *x == Tok::Id("as".into()))
        .is_some_and(|at| {
            matches!(&t[at + 1..], [Tok::Id(ty)] if NON_TEXT_PRIMITIVES.contains(&ty.as_str()))
        })
}

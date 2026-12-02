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

//! What a `#[cfg(test)]` attribute gates (#1862): the item after it (a module, a function, an impl, a use, a type, a
//! macro, ...), a `let` statement or a block statement (`if`, `match`, `loop`, `while`, `for`, `unsafe { .. }`,
//! `{ .. }`), up to its `;` or past its first `{ .. }`. On anything else (a match arm, a field, a
//! parameter, an enum variant, an expression) the attribute gates only that node, and the scanner does not drop it: the
//! node and the code after it are read as shipped code. Where the reading cannot tell, it fails safe the same way: an
//! item whose end is not reached before the bracket that closes its group gates nothing.

use super::lex::{Kind, Tok, close_of, id, is_p, str_at, tokens_are};

/// The tokens of `#[cfg(test)]`.
const CFG_TEST: [&str; 7] = ["#", "[", "cfg", "(", "test", ")", "]"];

/// Reserved keywords that start an item on their own (never an identifier, never an expression).
const ITEM_KEYWORDS: &[&str] = &[
    "fn", "mod", "use", "impl", "struct", "enum", "trait", "type", "static", "macro", "let",
];

/// The words that start a statement whose first `{ .. }` is its own (a pattern cannot start with one of them). Its end
/// is read at that first block, so an `else` after it is read as shipped code.
const BLOCK_STATEMENTS: &[&str] = &["if", "match", "loop", "while", "for"];

/// The words that may follow a qualifier (`async`, `unsafe`, `safe`, `default`) in an item: `async fn`, `unsafe impl`,
/// `default unsafe fn`, ...; anything else after a qualifier (`unsafe {`, `async move`) is an expression.
const AFTER_QUALIFIER: &[&str] = &[
    "fn", "impl", "trait", "mod", "extern", "unsafe", "safe", "async", "const", "type", "static",
    "auto",
];

/// Whether token `k` is inside what a `#[cfg(test)]` gates: the attribute, then the item (or `let`, or block statement)
/// up to its `;` or past its first `{ .. }`.
pub fn in_test_item(t: &[Tok], k: usize) -> bool {
    let mut j = 0;
    while j < t.len() {
        if !tokens_are(t, j, &CFG_TEST) {
            j += 1;
            continue;
        }
        let Some(end) = gated_end(t, j + CFG_TEST.len()) else {
            j += 1;
            continue;
        };
        if j <= k && k <= end {
            return true;
        }
        j = end.max(j + 1);
    }
    false
}

/// The index where what the attribute before `m` gates ends, or `None` when it gates no item (or the item's end is not
/// found inside the group that holds it).
fn gated_end(t: &[Tok], m: usize) -> Option<usize> {
    let m = past_attributes(t, m);
    item_at(t, past_visibility(t, m))
        .then(|| item_end(t, m))
        .flatten()
}

/// The index after the attributes `#[..]` that start at `m`.
fn past_attributes(t: &[Tok], mut m: usize) -> usize {
    while is_p(t, m, '#') && is_p(t, m + 1, '[') {
        m = close_of(t, m + 1) + 1;
    }
    m
}

/// The index after a visibility (`pub`, `pub(crate)`, `pub(in path)`) at `m`, or `m`.
fn past_visibility(t: &[Tok], m: usize) -> usize {
    if id(t, m) != Some("pub") {
        return m;
    }
    if is_p(t, m + 1, '(') {
        close_of(t, m + 1) + 1
    } else {
        m + 1
    }
}

/// Whether an item starts at `m` (after its attributes and visibility). The contextual words (`union`, `auto`,
/// `default`, `safe`, `macro_rules`) count only in the shape of an item, so a field, an arm or a binding of that name
/// is not one.
fn item_at(t: &[Tok], m: usize) -> bool {
    let Some(w) = id(t, m) else {
        return is_p(t, m, '{');
    };
    match w {
        w if ITEM_KEYWORDS.contains(&w) || BLOCK_STATEMENTS.contains(&w) => true,
        "const" => id(t, m + 1).is_some(),
        "unsafe" => is_p(t, m + 1, '{') || qualified_at(t, m + 1),
        "async" | "safe" | "default" => qualified_at(t, m + 1),
        "extern" => extern_at(t, m + 1),
        "auto" => id(t, m + 1) == Some("trait"),
        "union" => union_at(t, m + 1),
        "macro_rules" => is_p(t, m + 1, '!') && id(t, m + 2).is_some(),
        _ => macro_call_at(t, m),
    }
}

/// Whether the rest of an item follows a qualifier, at `m`.
fn qualified_at(t: &[Tok], m: usize) -> bool {
    id(t, m).is_some_and(|w| AFTER_QUALIFIER.contains(&w)) && item_at(t, m)
}

/// Whether an `extern` item continues at `m`: an optional ABI string, then `crate`, an extern block or a function.
fn extern_at(t: &[Tok], m: usize) -> bool {
    let m = m + usize::from(str_at(t, m).is_some());
    id(t, m) == Some("crate") || is_p(t, m, '{') || qualified_at(t, m)
}

/// Whether a `union` item continues at `m`: its name, then generics, a where clause or its fields.
fn union_at(t: &[Tok], m: usize) -> bool {
    id(t, m).is_some()
        && (is_p(t, m + 1, '{') || is_p(t, m + 1, '<') || id(t, m + 1) == Some("where"))
}

/// Whether a macro call that is an item or a statement starts at `m`: a path, `!`, then `(..);`, `[..];` or `{..}`. A
/// call in parentheses or brackets without its `;` (a pattern, an argument) is not one.
fn macro_call_at(t: &[Tok], mut m: usize) -> bool {
    while id(t, m).is_some() && is_p(t, m + 1, ':') && is_p(t, m + 2, ':') {
        m += 3;
    }
    if id(t, m).is_none() || !is_p(t, m + 1, '!') {
        return false;
    }
    let open = m + 2;
    let after = close_of(t, open) + 1;
    match t.get(open).map(|x| &x.kind) {
        Some(Kind::P('(' | '[')) => is_p(t, after, ';'),
        // a braced call is its own end: what it gates is the call alone, wherever it stands
        Some(Kind::P('{')) => true,
        _ => false,
    }
}

/// The index where the item at `m` ends: its `;` or the `}` that closes its body (groups in `(..)` and `[..]` on the way
/// are skipped whole), or the end of the tokens. `None` when a bracket that closes the group holding the item comes
/// first: the item is not what the reading took it for, and nothing after it is skipped.
fn item_end(t: &[Tok], m: usize) -> Option<usize> {
    let mut q = m;
    while q < t.len() {
        match t[q].kind {
            Kind::P(';') => return Some(q),
            Kind::P('{') => return Some(close_of(t, q)),
            Kind::P('(' | '[') => q = close_of(t, q) + 1,
            Kind::P(')' | ']' | '}') => return None,
            _ => q += 1,
        }
    }
    Some(t.len())
}

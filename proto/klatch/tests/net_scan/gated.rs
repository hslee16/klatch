//! What a `#[cfg(test)]` attribute gates (#1862): the item after it (a module, a function, an impl, a use, a type, a
//! macro, ...), a `let` statement or a block statement (`if` with its `else` chain, `match`, `loop`, `while`, `for`,
//! `unsafe { .. }`, `async { .. }`, `const { .. }`, a labelled block, `{ .. }`), up to its `;` or past its first
//! `{ .. }`; a match arm (up to its `,` or its block) and an expression statement (up to its `;`, only where a statement
//! can stand, #1897). On anything else (a field, a parameter, an enum variant, a generic parameter) the attribute gates
//! only that node, and the scanner does not drop it: the node and the code after it are read as shipped code. Where the
//! reading cannot tell, it fails safe the same way: an item whose end is not reached before the bracket that closes its
//! group gates nothing, and so does one that reaches a `$` (a macro body is not valid Rust before its expansion), and
//! a `#[cfg(test)]` inside a `macro_rules!` definition (#1904). A raw identifier (`r#fn`) is a name, never a keyword (#1896).

use super::lex::{Kind, Tok, close_of, id, is_p, is_sep, kw, tokenize, tokens_are};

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
/// `default unsafe fn`, ...; anything else after a qualifier (`unsafe {`, `async move`) is an expression. Adding `move`
/// here changes nothing (an equivalent mutant, #1897): `item_at` reads `move` as a macro call and finds none.
const AFTER_QUALIFIER: &[&str] = &[
    "fn", "impl", "trait", "mod", "extern", "unsafe", "safe", "async", "const", "type", "static",
    "auto",
];

/// Whether token `k` is inside what a `#[cfg(test)]` gates: the attribute, then the item (or `let`, block statement, match
/// arm or expression statement) up to its end.
pub fn in_test_item(t: &[Tok], k: usize) -> bool {
    test_item_ranges(t)
        .iter()
        .any(|&(j, end)| j <= k && k <= end)
}

/// The `(first, last)` token indexes of every `#[cfg(test)]` and what it gates, in order. One pass: a caller that asks about
/// every token of a file takes the ranges once (`in_test_item` takes them for each question).
pub fn test_item_ranges(t: &[Tok]) -> Vec<(usize, usize)> {
    let mut macros = macro_rules_bodies(t);
    macros.extend(macro_call_bodies(t));
    let mut ranges = Vec::new();
    let mut j = 0;
    while j < t.len() {
        // inside a `macro_rules!` definition or a macro call what an attribute gates depends on the expansion (`$( .. )*`,
        // `$b:block`, a matcher `$(#[$m:meta])*` that drops it), which the reading cannot tell: it gates nothing (#1907)
        if !tokens_are(t, j, &CFG_TEST) || inside_a_group(&macros, j) {
            j += 1;
            continue;
        }
        let Some(end) = gated_end(t, j) else {
            j += 1;
            continue;
        };
        ranges.push((j, end));
        j = end.max(j + 1);
    }
    ranges
}

/// The text of a source file with the items a `#[cfg(test)]` gates blanked out, wherever they stand (#1833, #2465): what
/// the tests of a module name is not what the shipped code does, but code that follows a test-only item is shipped. A line
/// keeps its place (a blank line stands for a gated one), so line numbers are those of the file. A string literal holds
/// every line it spans, not only the one where it opens (#2478). A line that holds both a gated and a shipped token (or a
/// part of one) is kept. A comment is no token, so its lines stay: a caller that must not read them strips them first.
pub fn shipped_code(text: &str) -> String {
    let tokens = tokenize(text);
    let ranges = test_item_ranges(&tokens);
    let mut has_shipped = std::collections::BTreeSet::new();
    let mut has_gated = std::collections::BTreeSet::new();
    for (k, tok) in tokens.iter().enumerate() {
        let lines = tok.line..=last_line(tok);
        if ranges.iter().any(|&(first, last)| first <= k && k <= last) {
            has_gated.extend(lines);
        } else {
            has_shipped.extend(lines);
        }
    }
    text.lines()
        .enumerate()
        .map(|(n, line)| {
            let gated_only = has_gated.contains(&(n + 1)) && !has_shipped.contains(&(n + 1));
            if gated_only { "" } else { line }
        })
        .collect::<Vec<&str>>()
        .join("\n")
}

/// The line where the token ends. Only a string literal spans lines: its quotes and hashes hold no newline, so the
/// newlines of its text are those it spans.
fn last_line(tok: &Tok) -> usize {
    match &tok.kind {
        Kind::Str(text) => tok.line + text.matches('\n').count(),
        _ => tok.line,
    }
}

/// Whether token `j` is strictly inside one of the `(open, close)` groups.
fn inside_a_group(groups: &[(usize, usize)], j: usize) -> bool {
    groups.iter().any(|&(open, close)| open < j && j < close)
}

/// The `(open, close)` indexes of the token tree of every macro call `name!( .. )`, `name![ .. ]` or `name! { .. }`
/// (nested ones lie inside their outer one). A macro may drop an attribute it is given and emit what the attribute wraps.
fn macro_call_bodies(t: &[Tok]) -> Vec<(usize, usize)> {
    (1..t.len())
        .filter(|&k| is_p(t, k, '!') && matches!(t[k - 1].kind, Kind::Id(_)))
        .filter(|&k| {
            matches!(
                t.get(k + 1).map(|x| &x.kind),
                Some(Kind::P('{' | '(' | '['))
            )
        })
        .map(|k| (k + 1, close_of(t, k + 1)))
        .collect()
}

/// The `(open, close)` indexes of the token tree of every `macro_rules! name { .. }` definition (the name is the token
/// before the group) (nested ones lie inside
/// their outer one).
fn macro_rules_bodies(t: &[Tok]) -> Vec<(usize, usize)> {
    (0..t.len())
        .filter(|&k| kw(t, k) == Some("macro_rules") && is_p(t, k + 1, '!'))
        .filter(|&k| {
            matches!(
                t.get(k + 3).map(|x| &x.kind),
                Some(Kind::P('{' | '(' | '['))
            )
        })
        .map(|k| (k + 3, close_of(t, k + 3)))
        .collect()
}

/// The index where what the attribute at `j` gates ends, or `None` when it gates nothing the reading drops (or the end is
/// not found inside the group that holds it).
fn gated_end(t: &[Tok], j: usize) -> Option<usize> {
    let m = past_attributes(t, j + CFG_TEST.len());
    let v = past_visibility(t, m);
    let before = before_attributes(t, j).map(|p| &t[p].kind);
    if item_at(t, v) && !const_parameter(t, v, before) {
        return if kw(t, v) == Some("if") {
            if_end(t, m)
        } else {
            item_end(t, m)
        };
    }
    // not an item: a match arm (after a `{`, `,` or `}`) or an expression statement (after a `;`, `{` or `}`)
    if matches!(before, Some(Kind::P('{' | ',' | '}')))
        && let Some(end) = arm_end(t, m)
    {
        return Some(end);
    }
    if matches!(before, Some(Kind::P(';' | '{' | '}'))) {
        return statement_end(t, m);
    }
    None
}

/// The index after the attributes `#[..]` that start at `m`.
fn past_attributes(t: &[Tok], mut m: usize) -> usize {
    while is_p(t, m, '#') && is_p(t, m + 1, '[') {
        m = close_of(t, m + 1) + 1;
    }
    m
}

/// The token that stands before the attributes that end at the attribute at `j` (the first attribute of the node), or
/// `None` at the start of the source.
fn before_attributes(t: &[Tok], mut j: usize) -> Option<usize> {
    loop {
        let p = j.checked_sub(1)?;
        if !is_p(t, p, ']') {
            return Some(p);
        }
        match attribute_hash(t, open_bracket_of(t, p)?) {
            Some(hash) => j = hash,
            None => return Some(p),
        }
    }
}

/// The `[` that opens the group closed by the `]` at `close`.
fn open_bracket_of(t: &[Tok], close: usize) -> Option<usize> {
    let mut depth = 0i32;
    (0..=close).rev().find(|&q| {
        match t[q].kind {
            Kind::P(']') => depth += 1,
            Kind::P('[') => depth -= 1,
            _ => {}
        }
        depth == 0
    })
}

/// The `#` of the attribute whose `[` is at `open` (`#[..]`, or `#![..]`), or `None` when the group is not an attribute.
fn attribute_hash(t: &[Tok], open: usize) -> Option<usize> {
    let before = if open > 0 && is_p(t, open - 1, '!') {
        open.checked_sub(2)
    } else {
        open.checked_sub(1)
    };
    before.filter(|&h| is_p(t, h, '#'))
}

/// The index after a visibility (`pub`, `pub(crate)`, `pub(in path)`) at `m`, or `m`.
fn past_visibility(t: &[Tok], m: usize) -> usize {
    if kw(t, m) != Some("pub") {
        return m;
    }
    if is_p(t, m + 1, '(') {
        close_of(t, m + 1) + 1
    } else {
        m + 1
    }
}

/// Whether the `const` at `v` is a const generic parameter (`<const N: usize>`, `<A, const N: usize>`), not an item: it
/// stands after the `<` or `,` of a generic list, never where an item can. `before` is the token before its attributes.
fn const_parameter(t: &[Tok], v: usize, before: Option<&Kind>) -> bool {
    kw(t, v) == Some("const") && matches!(before, Some(Kind::P('<' | ',')))
}

/// Whether an item (or a statement the attribute gates whole) starts at `m` (after its attributes and visibility). The
/// contextual words (`union`, `auto`, `default`, `safe`, `macro_rules`) count only in the shape of an item, so a field, an
/// arm or a binding of that name is not one. A raw identifier is never a keyword.
fn item_at(t: &[Tok], m: usize) -> bool {
    let Some(w) = kw(t, m) else {
        return block_or_macro_at(t, m);
    };
    match w {
        w if ITEM_KEYWORDS.contains(&w) || BLOCK_STATEMENTS.contains(&w) => true,
        "const" => id(t, m + 1).is_some() || is_p(t, m + 1, '{'),
        "unsafe" => is_p(t, m + 1, '{') || qualified_at(t, m + 1),
        "async" => async_block_at(t, m + 1) || qualified_at(t, m + 1),
        "safe" | "default" => qualified_at(t, m + 1),
        // `extern` always starts an item (a crate, a block, a function); only a raw `r#extern` is a name
        "extern" => true,
        "auto" => kw(t, m + 1) == Some("trait"),
        "union" => union_at(t, m + 1),
        "macro_rules" => is_p(t, m + 1, '!') && id(t, m + 2).is_some(),
        _ => macro_call_at(t, m),
    }
}

/// Whether a statement that starts with no keyword begins at `m`: a block, a labelled block or loop, or a macro call.
fn block_or_macro_at(t: &[Tok], m: usize) -> bool {
    let starts_a_path = id(t, m).is_some() || is_sep(t, m);
    is_p(t, m, '{') || labelled_at(t, m) || (starts_a_path && macro_call_at(t, m))
}

/// Whether the rest of an item follows a qualifier, at `m`.
fn qualified_at(t: &[Tok], m: usize) -> bool {
    kw(t, m).is_some_and(|w| AFTER_QUALIFIER.contains(&w)) && item_at(t, m)
}

/// Whether the body of an `async` block starts at `m` (`async {`, `async move {`), not a closure (`async move ||`).
fn async_block_at(t: &[Tok], m: usize) -> bool {
    let after_move = kw(t, m) == Some("move") && is_p(t, m + 1, '{');
    is_p(t, m, '{') || after_move
}

/// Whether a labelled block or loop starts at `m`. The tokenizer drops a lifetime, so the label `'a:` is the `:` alone; a
/// lifetime parameter with a bound (`<'a: 'b>`) is not followed by a block.
fn labelled_at(t: &[Tok], m: usize) -> bool {
    let labels_a_loop = kw(t, m + 1).is_some_and(|w| matches!(w, "loop" | "while" | "for"));
    is_p(t, m, ':') && (is_p(t, m + 1, '{') || labels_a_loop)
}

/// Whether a `union` item continues at `m`: its name, then generics, a where clause or its fields.
fn union_at(t: &[Tok], m: usize) -> bool {
    let continues = is_p(t, m + 1, '{') || is_p(t, m + 1, '<') || kw(t, m + 1) == Some("where");
    id(t, m).is_some() && continues
}

/// Whether a macro call that is an item or a statement starts at `m`: a path (it may start with `::`), `!`, then `(..);`,
/// `[..];` or `{..}`. A call in parentheses or brackets without its `;` (a pattern, an argument) is not one.
fn macro_call_at(t: &[Tok], mut m: usize) -> bool {
    if is_sep(t, m) {
        m += 2;
    }
    while id(t, m).is_some() && is_sep(t, m + 1) {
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

/// What one token does to a `walk` over the tokens.
enum Step {
    /// The walk ends with this answer.
    Done(Option<usize>),
    /// The walk goes on at this index (past a group).
    Jump(usize),
    /// The walk goes on at the next token.
    Next,
}

/// Walks the tokens from `m`, asking `step` what each one does. A `$` ends the walk with `None` (a macro body is not valid
/// Rust before its expansion); running off the end of the tokens gives `at_end`.
fn walk(
    t: &[Tok],
    m: usize,
    at_end: Option<usize>,
    step: fn(&[Tok], usize) -> Step,
) -> Option<usize> {
    let mut q = m;
    while q < t.len() {
        if matches!(t[q].kind, Kind::P('$')) {
            return None;
        }
        match step(t, q) {
            Step::Done(end) => return end,
            Step::Jump(next) => q = next,
            Step::Next => q += 1,
        }
    }
    at_end
}

/// The index where the item at `m` ends: its `;` or the `}` that closes its body (groups in `(..)` and `[..]` on the way
/// are skipped whole), or the end of the tokens. `None` when a bracket that closes the group holding the item comes
/// first: the item is not what the reading took it for, and nothing after it is skipped.
fn item_end(t: &[Tok], m: usize) -> Option<usize> {
    walk(t, m, Some(t.len()), |t, q| match t[q].kind {
        Kind::P(';') => Step::Done(Some(q)),
        Kind::P('{') => Step::Done(Some(close_of(t, q))),
        Kind::P('(' | '[') => Step::Jump(close_of(t, q) + 1),
        Kind::P(')' | ']' | '}') => Step::Done(None),
        _ => Step::Next,
    })
}

/// The index where the `if` at `m` ends: its first block, then every `else { .. }` and `else if .. { .. }` after it, as
/// rustc gates the whole `if` chain. `None` as `item_end`.
fn if_end(t: &[Tok], m: usize) -> Option<usize> {
    let mut end = item_end(t, m)?;
    while is_p(t, end, '}') && kw(t, end + 1) == Some("else") {
        let n = end + 2;
        if is_p(t, n, '{') {
            end = close_of(t, n);
        } else if kw(t, n) == Some("if") {
            end = item_end(t, n).filter(|&e| is_p(t, e, '}'))?;
        } else {
            break;
        }
    }
    Some(end)
}

/// The index where the match arm that starts at `m` ends, or `None` when `m` does not start an arm: its pattern (and
/// guard) reach a `=>` before a `,`, a `;`, or a bracket that closes the group. The arm ends at the `}` of a block body, or
/// before the `,` (or closing bracket) after an expression body.
fn arm_end(t: &[Tok], m: usize) -> Option<usize> {
    walk(t, m, None, |t, q| match t[q].kind {
        Kind::P('(' | '[' | '{') => Step::Jump(close_of(t, q) + 1),
        Kind::P('=') if is_p(t, q + 1, '>') => Step::Done(arm_body_end(t, q + 2)),
        Kind::P(',' | ';' | ')' | ']' | '}' | '>') => Step::Done(None),
        _ => Step::Next,
    })
}

/// The index where the body of a match arm that starts at `body` ends: a block-like body ends at its own `}` (its comma
/// may be left out, and the next arm follows it), any other before the `,` or closing bracket.
fn arm_body_end(t: &[Tok], body: usize) -> Option<usize> {
    block_like_end(t, body).or_else(|| expression_end(t, body).filter(|&e| e >= body))
}

/// The index of the `}` that ends the block-like expression at `m` (`{ .. }`, `if` with its `else` chain, `match`, `loop`,
/// `while`, `for`, `unsafe { .. }`, `const { .. }`, a labelled block or loop), or `None` when `m` starts something else.
/// As a match arm body it needs no comma after it.
fn block_like_end(t: &[Tok], m: usize) -> Option<usize> {
    let end = match kw(t, m) {
        None if is_p(t, m, '{') => Some(close_of(t, m)),
        None if labelled_at(t, m) => block_like_end(t, m + 1),
        Some("if") => if_end(t, m),
        Some("match" | "loop" | "while" | "for") => item_end(t, m),
        Some("unsafe" | "const") if is_p(t, m + 1, '{') => Some(close_of(t, m + 1)),
        _ => None,
    };
    end.filter(|&e| is_p(t, e, '}'))
}

/// The index of the last token of the expression that starts at `m`: before the `,` or closing bracket at its depth.
fn expression_end(t: &[Tok], m: usize) -> Option<usize> {
    walk(t, m, None, |t, q| match t[q].kind {
        Kind::P('(' | '[' | '{') => Step::Jump(close_of(t, q) + 1),
        Kind::P(',' | ';' | ')' | ']' | '}') => Step::Done(q.checked_sub(1)),
        _ => Step::Next,
    })
}

/// The index of the `;` that ends the expression statement that starts at `m`, or `None` when a `,`, a bracket that closes
/// the group, a block or an arrow comes first (a closure parameter, a field or a parameter is not a statement).
fn statement_end(t: &[Tok], m: usize) -> Option<usize> {
    walk(t, m, None, |t, q| match t[q].kind {
        Kind::P(';') => Step::Done(Some(q)),
        Kind::P('(' | '[') => Step::Jump(close_of(t, q) + 1),
        Kind::P('=') if is_p(t, q + 1, '>') => Step::Done(None),
        Kind::P('{' | ',' | ')' | ']' | '}') => Step::Done(None),
        _ => Step::Next,
    })
}

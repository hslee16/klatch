//! Helpers over a token sequence: groups, top-level pieces, the text of tokens, and the removal of `#[cfg(test)]`
//! items.

use super::lex::{Tok, tokenize};

/// The index of the token that closes the group opened at `open` (`(`, `[` or `{`).
pub(super) fn close_of(t: &[Tok], open: usize) -> usize {
    let mut depth = 0;
    for (k, tok) in t.iter().enumerate().skip(open) {
        match tok {
            Tok::P('(' | '[' | '{') => depth += 1,
            Tok::P(')' | ']' | '}') => {
                depth -= 1;
                if depth == 0 {
                    return k;
                }
            }
            _ => {}
        }
    }
    t.len().saturating_sub(1)
}

/// The tokens without any `#[cfg(test)]` item (a module, function, use or impl): the attribute and the item after it.
/// A file that starts with `#![cfg(test)]` is test code as a whole.
pub(super) fn without_test_items(t: &[Tok]) -> Vec<Tok> {
    // the inner attribute is matched up to its `)`, as it always was
    if t.starts_with(&tokenize("#![cfg(test)")) {
        return Vec::new();
    }
    let attr = tokenize("#[cfg(test)]");
    let mut out = Vec::new();
    let mut k = 0;
    while k < t.len() {
        if t[k..].starts_with(&attr) {
            k = past_test_item(t, k + attr.len());
        } else {
            out.push(t[k].clone());
            k += 1;
        }
    }
    out
}

/// The index after the item whose attributes start at `k`: its other attributes, then the item up to a `;` or past a
/// `{..}` block at depth 0.
fn past_test_item(t: &[Tok], mut k: usize) -> usize {
    while t.get(k) == Some(&Tok::P('#')) && t.get(k + 1) == Some(&Tok::P('[')) {
        k = close_of(t, k + 1) + 1;
    }
    while k < t.len() {
        match &t[k] {
            Tok::P(';') => return k + 1,
            Tok::P('{') => return close_of(t, k) + 1,
            Tok::P('(' | '[') => k = close_of(t, k) + 1,
            _ => k += 1,
        }
    }
    k
}

/// The tokens written back as text: an identifier as is, a string in its Debug form, a number as `0`.
pub(super) fn text_of(t: &[Tok]) -> String {
    t.iter()
        .map(|x| match x {
            Tok::Id(s) => s.clone(),
            Tok::Str(s) => format!("{s:?}"),
            Tok::Num => "0".into(),
            Tok::P(c) => c.to_string(),
        })
        .collect()
}

/// The top-level comma-separated pieces of the tokens between a group's brackets.
pub(super) fn split_args(t: &[Tok]) -> Vec<&[Tok]> {
    let mut out = Vec::new();
    let (mut depth, mut st) = (0i32, 0);
    for (k, tok) in t.iter().enumerate() {
        match tok {
            Tok::P('(' | '[' | '{') => depth += 1,
            Tok::P(')' | ']' | '}') => depth -= 1,
            Tok::P(',') if depth == 0 => {
                out.push(&t[st..k]);
                st = k + 1;
            }
            _ => {}
        }
    }
    if st < t.len() {
        out.push(&t[st..]);
    }
    out
}

/// The tokens of one file with the lookups every pass uses.
pub(super) struct Code {
    pub t: Vec<Tok>,
}

impl Code {
    /// The tokens of `src` without its test items.
    pub fn read(src: &str) -> Code {
        Code {
            t: without_test_items(&tokenize(src)),
        }
    }

    pub fn len(&self) -> usize {
        self.t.len()
    }

    /// The identifier at `k`, if the token there is one.
    pub fn id(&self, k: usize) -> Option<&str> {
        match self.t.get(k) {
            Some(Tok::Id(s)) => Some(s.as_str()),
            _ => None,
        }
    }

    /// Whether the token at `k` is the punctuation `c`.
    pub fn p(&self, k: usize, c: char) -> bool {
        self.t.get(k) == Some(&Tok::P(c))
    }

    /// The identifier just before `k` (none at the start).
    pub fn prev_id(&self, k: usize) -> Option<&str> {
        k.checked_sub(1).and_then(|j| self.id(j))
    }

    /// Whether the token just before `k` is the punctuation `c`.
    pub fn prev_p(&self, k: usize, c: char) -> bool {
        k.checked_sub(1).is_some_and(|j| self.p(j, c))
    }

    pub fn close(&self, open: usize) -> usize {
        close_of(&self.t, open)
    }

    /// The first `k` in `from..` where `want` holds.
    pub fn find(&self, from: usize, want: impl Fn(usize) -> bool) -> Option<usize> {
        (from..self.t.len()).find(|&j| want(j))
    }

    /// The span (the open and the close parenthesis) of a call whose name is at `k`, if a `(` follows the name.
    pub fn call_at(&self, k: usize) -> Option<(usize, usize)> {
        self.p(k + 1, '(').then(|| (k + 1, self.close(k + 1)))
    }

    /// The identifiers in `a..b`.
    pub fn ids_in(&self, a: usize, b: usize) -> impl Iterator<Item = &str> {
        (a..b).filter_map(|j| self.id(j))
    }
}

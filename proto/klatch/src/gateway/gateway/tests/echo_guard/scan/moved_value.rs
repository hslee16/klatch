//! The moved values of a scan: a sink argument that puts a value into the error text with no conversion, a bare field
//! path or a text parameter of a public function, seen directly or through a tuple let, a pattern or a block (#1870,
//! #1902, #1918, #1929).

use super::super::exempt::{in_arm_pattern, in_let_pattern, rebinds};
use super::super::items::{Func, elements};
use super::super::lex::Tok;
use super::super::rules::{MOVING_SINKS, SINKS, block_values, is_const_root, is_safe};
use super::super::tokens::{Code, close_of};
use super::{Scan, strip_ref};

/// The tokens inside one pair of parentheses that wraps the whole value, `(m)` gives `m`; `(a).f()` and a call are not
/// one (a tuple `(a, b)` gives `a, b`, which is no value and so reads as nothing) (#1929).
pub(super) fn unparenthesised(value: &[Tok]) -> Option<&[Tok]> {
    let inner = value
        .strip_prefix(&[Tok::P('(')])?
        .strip_suffix(&[Tok::P(')')])?;
    (close_of(value, 0) == value.len() - 1).then_some(inner)
}

/// Whether the tokens are a bare path of fields: `req.member`, `req.pair.0`.
pub(super) fn is_field_path(value: &[Tok]) -> bool {
    value.len() > 2
        && value.iter().enumerate().all(|(k, t)| match t {
            Tok::Id(_) | Tok::Num => k % 2 == 0,
            Tok::P('.') => k % 2 == 1,
            _ => false,
        })
        && matches!(value.last(), Some(Tok::Id(_) | Tok::Num))
}

/// Whether the name at `k` of the value is the `take` of `mem::take`.
fn is_mem_take_at(value: &[Tok], k: usize) -> bool {
    k >= 3 && value[k - 2..k] == [Tok::P(':'), Tok::P(':')] && value[k - 3] == Tok::Id("mem".into())
}

/// The place `std::mem::take(&mut place)` empties, or nothing for any other value.
fn taken(value: &[Tok]) -> &[Tok] {
    let at = value
        .iter()
        .position(|t| *t == Tok::Id("take".into()))
        .filter(|&k| is_mem_take_at(value, k));
    let Some(k) = at else {
        return &[];
    };
    let inner = value
        .get(k + 2..value.len().saturating_sub(1))
        .unwrap_or(&[]);
    let inner = inner.strip_prefix(&[Tok::P('&')]).unwrap_or(inner);
    inner.strip_prefix(&[Tok::Id("mut".into())]).unwrap_or(&[])
}

/// The nearest `open` token before `j` that no later `close` token closes (the group that holds `j`).
fn enclosing_open(code: &Code, j: usize, open: char, close: char) -> Option<usize> {
    let mut depth = 0i32;
    (0..j).rev().find(|&m| match &code.t[m] {
        Tok::P(c) if *c == close => {
            depth += 1;
            false
        }
        Tok::P(c) if *c == open && depth == 0 => true,
        Tok::P(c) if *c == open => {
            depth -= 1;
            false
        }
        _ => false,
    })
}

/// The name a pattern source gives: a plain name, or `Some(name)` and `Ok(name)`.
fn plain_source(source: &[Tok]) -> Option<&str> {
    match strip_ref(source) {
        [Tok::Id(p)] => Some(p.as_str()),
        [Tok::Id(w), Tok::P('('), Tok::Id(p), Tok::P(')')] if w == "Some" || w == "Ok" => {
            Some(p.as_str())
        }
        _ => None,
    }
}

/// Whether `p` is a text parameter of the public function `f` that is not bound again between its start and `at`.
fn is_unrebound_text_param(code: &Code, f: &Func, at: usize, p: &str) -> bool {
    f.public && f.owned.iter().any(|o| o == p) && !rebinds(code, f.start, at, p)
}

impl Scan<'_> {
    /// Whether the sink opened at `a` moves a value into the text with no conversion: a constructor that holds the
    /// message as given, or a helper of the file that makes an error.
    pub(super) fn is_moving_sink(&self, a: usize) -> bool {
        self.code.prev_id(a).is_some_and(|s| {
            MOVING_SINKS.contains(&s)
                || (!SINKS.contains(&s) && self.sinks.error_names.iter().any(|n| n == s))
        })
    }

    /// Whether a sink argument (in the constructor opened at `a`) moves a value into the text
    /// with no conversion: a bare field path (`req.member`), or a bare `String` parameter of a public function, whose
    /// callers in other files are not read (#1870). A private helper's parameter is read at its callers instead.
    pub(super) fn is_moved_value(&self, a: usize, value: &[Tok]) -> bool {
        if !self.is_moving_sink(a) || is_safe(value) {
            return false;
        }
        // a parenthesised value moves what is inside: `Error::Invalid((m))` (#1929)
        if let Some(inner) = unparenthesised(value) {
            return self.is_moved_value(a, inner);
        }
        // a block, `if` or `match` argument moves what each of its branches gives (#1902)
        if block_values(value).any(|v| !is_const_root(v) && self.is_moved_value(a, v)) {
            return true;
        }
        let [Tok::Id(name)] = value else {
            // `req.member`, `req.pair.0`, and the value a `std::mem::take(&mut req.member)` moves out (#1918)
            return is_field_path(value) || is_field_path(taken(value));
        };
        self.is_moved_name(name, a)
    }

    /// Whether the plain name used at `a` is a text parameter of the public function around it, or is bound to one by
    /// a tuple let or a pattern.
    fn is_moved_name(&self, name: &str, a: usize) -> bool {
        self.is_moved_by_a_tuple_let(name, a)
            || self.items.fns.iter().any(|f| {
                f.public
                    && f.start <= a
                    && a <= f.end
                    && (is_unrebound_text_param(self.code, f, a, name)
                        || self.is_alias_of_a_parameter(f, name, a))
            })
    }

    /// Whether `name`, used at `a`, is bound by `let (x, name) = (v, w);` to the element that is a bare field path or a
    /// text parameter of the public function around it (#1918).
    fn is_moved_by_a_tuple_let(&self, name: &str, a: usize) -> bool {
        let code = self.code;
        let Some(f) = self.items.fn_at(a) else {
            return false;
        };
        (f.start + 1..a)
            .filter(|&j| code.id(j) == Some(name))
            .any(|j| {
                self.tuple_let_element(j).is_some_and(|value| {
                    is_field_path(value)
                        || matches!(value, [Tok::Id(p)] if is_unrebound_text_param(code, f, j, p))
                })
            })
    }

    /// The element of the initialiser that the name at `j` is bound to by `let (x, y) = (v, w);`.
    fn tuple_let_element(&self, j: usize) -> Option<&[Tok]> {
        let code = self.code;
        let open = enclosing_open(code, j, '(', ')').filter(|&o| code.prev_id(o) == Some("let"))?;
        let close = code.close(open);
        if !(code.p(close + 1, '=') && code.p(close + 2, '(')) {
            return None;
        }
        let starts = elements(code, open);
        let pos = starts.iter().rposition(|&st| st <= j).unwrap_or(0);
        let init = close + 2;
        let init_starts = elements(code, init);
        let from = *init_starts.get(pos)?;
        let to = init_starts.get(pos + 1).map_or(code.close(init), |n| n - 1);
        Some(code.t.get(from..to).unwrap_or(&[]))
    }

    /// The tokens a pattern binding at `j` takes its value from: the initialiser of a `let` or `if let`, or the scrutinee
    /// of the `match` whose arm it is (#1918).
    fn pattern_source(&self, j: usize) -> Option<&[Tok]> {
        if in_let_pattern(self.code, j) {
            return self.let_source(j);
        }
        if in_arm_pattern(self.code, j) {
            return self.match_scrutinee(j);
        }
        None
    }

    /// The initialiser of the let that has the pattern at `j`: from its `=` to the `;` or `{` that ends it.
    fn let_source(&self, j: usize) -> Option<&[Tok]> {
        let code = self.code;
        let eq = (j + 1..code.len().min(j + 40))
            .find(|&m| code.p(m, '=') && !code.p(m + 1, '=') && !code.p(m + 1, '>'))?;
        let end = (eq + 1..code.len()).find(|&m| code.p(m, ';') || code.p(m, '{'))?;
        code.t.get(eq + 1..end)
    }

    /// The scrutinee of the `match` that has the arm pattern at `j`.
    fn match_scrutinee(&self, j: usize) -> Option<&[Tok]> {
        let code = self.code;
        let open = enclosing_open(code, j, '{', '}')?;
        let at = (open.saturating_sub(40)..open)
            .rev()
            .find(|&m| code.id(m) == Some("match"))?;
        code.t.get(at + 1..open)
    }

    /// Whether the name at `j` is a field of a struct pattern (`let P { member, .. } = r`), not the name of the let.
    fn in_struct_pattern(&self, j: usize) -> bool {
        let code = self.code;
        in_let_pattern(code, j)
            && (0..j).rev().take(12).any(|m| code.p(m, '{'))
            && !(0..j)
                .rev()
                .take(12)
                .any(|m| code.id(m) == Some("let") && m + 1 == j)
    }

    /// Whether `name`, used at `a` in `f`, is bound by a pattern from a parameter: `match member { m => .. }`,
    /// `if let Some(m) = Some(member)`, or a field of a struct pattern taken from a parameter (`let P { member, .. } = r`).
    fn is_alias_of_a_parameter(&self, f: &Func, name: &str, a: usize) -> bool {
        let code = self.code;
        let params = self.items.params_within(f.start, f.end);
        (f.start + 1..a)
            .filter(|&j| code.id(j) == Some(name))
            .any(|j| {
                let Some(p) = self.pattern_source(j).and_then(plain_source) else {
                    return false;
                };
                is_unrebound_text_param(code, f, j, p)
                    || (self.in_struct_pattern(j) && params.iter().any(|q| q.as_str() == p))
            })
    }
}

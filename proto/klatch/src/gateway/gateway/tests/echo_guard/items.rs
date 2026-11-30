//! The items of a file the scanner needs: its functions, the parameters of each function and closure, and its let
//! statements.

use super::lex::Tok;
use super::tokens::{Code, split_args};

/// A function with a body: its name, the span of the body, whether the return type is text or an error, whether it
/// is visible outside its module (callers in other files are not read), and its parameter names by position (a
/// receiver `self` is not one).
pub(super) struct Func {
    pub name: String,
    pub start: usize,
    pub end: usize,
    pub texty: bool,
    pub public: bool,
    pub params: Vec<Vec<String>>,
    /// The parameters whose type is an owned `String` (a value a constructor can take as it is).
    pub owned: Vec<String>,
    /// The parameters whose type is `&'static str`: text of the code, never a caller's (#1901).
    pub statics: Vec<String>,
}

/// The parameter names of a function (by body span) or a closure (from its `|..|` to the end of its statement).
pub(super) struct Params {
    pub start: usize,
    pub end: usize,
    pub names: Vec<String>,
}

/// A let statement: the name it binds, its span, and whether it binds a closure.
pub(super) struct Let {
    pub name: String,
    pub start: usize,
    pub end: usize,
    pub closure: bool,
}

pub(super) struct Items {
    pub fns: Vec<Func>,
    pub params: Vec<Params>,
    pub lets: Vec<Let>,
}

impl Items {
    pub fn read(code: &Code) -> Items {
        let mut items = Items {
            fns: Vec::new(),
            params: Vec::new(),
            lets: Vec::new(),
        };
        for k in 0..code.len() {
            if let Some((func, params)) = function_at(code, k) {
                items.fns.push(func);
                items.params.push(params);
            }
            items.params.extend(closure_params_at(code, k));
            items.lets.extend(let_at(code, k));
        }
        items
    }

    pub fn closure_lets(&self) -> impl Iterator<Item = &Let> {
        self.lets.iter().filter(|l| l.closure)
    }

    /// The parameter names of the functions and closures that start in `a..=b`.
    pub fn params_within(&self, a: usize, b: usize) -> Vec<&String> {
        self.params
            .iter()
            .filter(|p| a <= p.start && p.start <= b)
            .flat_map(|p| p.names.iter())
            .collect()
    }

    /// The innermost function around `k`, if any.
    pub fn fn_at(&self, k: usize) -> Option<&Func> {
        self.fns
            .iter()
            .filter(|f| f.start <= k && k <= f.end)
            .min_by_key(|f| f.end - f.start)
    }

    /// The body start of the innermost function around `k`, if any.
    pub fn fn_start_at(&self, k: usize) -> Option<usize> {
        self.fn_at(k).map(|f| f.start)
    }

    /// The name of the innermost function around `k` (empty outside any).
    pub fn func_at(&self, k: usize) -> String {
        self.fn_at(k).map(|f| f.name.clone()).unwrap_or_default()
    }
}

/// The function whose `fn` is at `k`, with its parameters, when it has a body.
fn function_at(code: &Code, k: usize) -> Option<(Func, Params)> {
    if code.id(k) != Some("fn") {
        return None;
    }
    let name = code.id(k + 1)?;
    // the parameters, then the return type up to the body
    let open = code.find(k + 2, |j| code.p(j, '('))?;
    let close = code.close(open);
    let body = (close + 1..code.len())
        .find(|&j| code.p(j, '{') || code.p(j, ';'))
        .unwrap_or(code.len());
    if !code.p(body, '{') {
        return None;
    }
    let end = code.close(body);
    let texty = (close + 1..body).any(|j| matches!(code.id(j), Some("String" | "Error")));
    // the names by position are only those the parameter list reads as names
    let names = fn_param_names(code, open, close);
    let func = Func {
        name: name.to_string(),
        start: body,
        end,
        texty,
        public: is_public(code, k),
        owned: owned_params(code, open, close),
        statics: static_params(code, open, close),
        params: fn_param_positions(code, open, close)
            .into_iter()
            .map(|at| at.into_iter().filter(|n| names.contains(n)).collect())
            .collect(),
    };
    let params = Params {
        start: body,
        end,
        names,
    };
    Some((func, params))
}

/// Whether the `fn` at `k` has a visibility (`pub`, `pub(crate)`), past `const`, `async`, `unsafe` and `extern "C"`.
fn is_public(code: &Code, mut k: usize) -> bool {
    while k > 0 {
        k -= 1;
        match &code.t[k] {
            Tok::Id(w) if w == "pub" => return true,
            Tok::Id(w) if ["const", "async", "unsafe", "extern"].contains(&w.as_str()) => {}
            Tok::Str(_) => {}
            Tok::P(')') => return opened_after_pub(code, k),
            _ => return false,
        }
    }
    false
}

/// Whether the `)` at `k` closes a `pub(..)`.
fn opened_after_pub(code: &Code, k: usize) -> bool {
    let open = (0..k).rev().find(|&j| code.p(j, '(') && code.close(j) == k);
    open.is_some_and(|j| code.prev_id(j) == Some("pub"))
}

/// The names in a parameter list `(a: A, (b, c): (B, C))`.
fn fn_param_names(code: &Code, open: usize, close: usize) -> Vec<String> {
    let mut names: Vec<String> = (open + 1..close)
        .filter(|&j| code.p(j + 1, ':') && !code.p(j + 2, ':'))
        .filter_map(|j| code.id(j).map(str::to_string))
        .collect();
    // a tuple pattern `(a, b): (T, U)`
    for j in open + 1..close {
        if code.p(j, '(') && code.p(code.close(j) + 1, ':') {
            names.extend(code.ids_in(j + 1, code.close(j)).map(str::to_string));
        }
    }
    names
}

/// The names of the parameters of type `String` (not a reference): `name: String`, `mut name: String`.
fn owned_params(code: &Code, open: usize, close: usize) -> Vec<String> {
    (open + 1..close)
        .filter(|&j| code.p(j + 1, ':') && !code.p(j + 2, ':') && code.id(j + 2) == Some("String"))
        .filter_map(|j| code.id(j).map(str::to_string))
        .collect()
}

/// Whether the type tokens are exactly `&'static str`.
fn is_static_str(ty: &[Tok]) -> bool {
    ty == [
        Tok::P('&'),
        Tok::Id("'static".into()),
        Tok::Id("str".into()),
    ]
}

/// The names of the parameters of type `&'static str`: `why: &'static str`, and the parts of a tuple pattern whose
/// type part is one, `(rule, reason): (&'static str, &'static str)`.
fn static_params(code: &Code, open: usize, close: usize) -> Vec<String> {
    split_args(code.inner(open, close))
        .into_iter()
        .filter_map(|piece| {
            // the first `:` of a parameter is the one before its type (the `::` guard of a path in the pattern is never
            // reached by a valid parameter, so no case pins it)
            let colon = (0..piece.len())
                .find(|&m| piece[m] == Tok::P(':') && piece.get(m + 1) != Some(&Tok::P(':')))?;
            Some(static_names(&piece[..colon], &piece[colon + 1..]))
        })
        .flatten()
        .collect()
}

/// The names a parameter `pattern: ty` binds to a `&'static str`.
fn static_names(pattern: &[Tok], ty: &[Tok]) -> Vec<String> {
    if is_static_str(ty) {
        return plain_name(pattern).into_iter().collect();
    }
    let (Some(ps), Some(ts)) = (tuple_parts(pattern), tuple_parts(ty)) else {
        return Vec::new();
    };
    ps.iter()
        .zip(&ts)
        .filter(|(_, t)| is_static_str(t))
        .filter_map(|(p, _)| plain_name(p))
        .collect()
}

/// The parts of a tuple `(a, b)`.
fn tuple_parts(t: &[Tok]) -> Option<Vec<&[Tok]>> {
    match t {
        [Tok::P('('), inner @ .., Tok::P(')')] => Some(split_args(inner)),
        _ => None,
    }
}

/// The name a pattern binds when it is one name, `name` or `mut name`. (A lone `ref` is no pattern, so the `ref` guard
/// changes no result; no case pins it.)
fn plain_name(p: &[Tok]) -> Option<String> {
    match p {
        [Tok::Id(n)] if n != "mut" && n != "ref" => Some(n.clone()),
        [Tok::Id(m), Tok::Id(n)] if m == "mut" => Some(n.clone()),
        _ => None,
    }
}

/// The names each parameter of a list binds, by position: `(a: A, (b, c): (B, C))` is `[[a], [b, c]]`; a receiver
/// (`self`, `&mut self`) is left out, as a method call passes it before the `.`.
fn fn_param_positions(code: &Code, open: usize, close: usize) -> Vec<Vec<String>> {
    split_args(code.inner(open, close))
        .into_iter()
        .map(|piece| {
            let colon = (0..piece.len())
                .find(|&m| piece[m] == Tok::P(':') && piece.get(m + 1) != Some(&Tok::P(':')));
            piece[..colon.unwrap_or(piece.len())]
                .iter()
                .filter_map(|x| match x {
                    Tok::Id(n) if n != "mut" && n != "ref" => Some(n.clone()),
                    _ => None,
                })
                .collect::<Vec<String>>()
        })
        .filter(|names| names.first().is_none_or(|n| n != "self"))
        .collect()
}

/// The parameters of a closure `|a, b: T|` that opens at `k` after a `=` or a `move`; its body is the rest of the
/// statement.
fn closure_params_at(code: &Code, k: usize) -> Option<Params> {
    let opens = code.p(k, '|')
        && (code.p(k + 1, '|') || code.id(k + 1).is_some())
        && (code.prev_p(k, '=') || code.prev_id(k) == Some("move"));
    if !opens {
        return None;
    }
    let close = code.find(k + 1, |j| code.p(j, '|'))?;
    let names = (k + 1..close)
        .filter(|&j| code.p(j + 1, ':') || code.p(j + 1, ',') || j + 1 == close)
        .filter_map(|j| code.id(j).map(str::to_string))
        .collect();
    let end = code
        .find(close, |j| code.p(j, ';'))
        .unwrap_or(code.len().saturating_sub(1));
    Some(Params {
        start: close,
        end,
        names,
    })
}

/// The let statement at `k`: `let [mut] name ...` up to its `;` at depth 0 or the close of its block.
fn let_at(code: &Code, k: usize) -> Option<Let> {
    if code.id(k) != Some("let") {
        return None;
    }
    let j = if code.id(k + 1) == Some("mut") {
        k + 2
    } else {
        k + 1
    };
    let name = code.id(j)?;
    let end = statement_end(&code.t, k);
    // `= |..|` or `= move |..|`, with an optional `: type` after the name
    let eq = (j + 1..end).find(|&m| code.p(m, '='));
    let closure = eq.is_some_and(|e| {
        code.p(e + 1, '|') || (code.id(e + 1) == Some("move") && code.p(e + 2, '|'))
    });
    Some(Let {
        name: name.to_string(),
        start: k,
        end,
        closure,
    })
}

/// The index of the `;` at depth 0 that ends the statement starting at `k`, or of the bracket that closes the block
/// it is in.
fn statement_end(t: &[Tok], k: usize) -> usize {
    let mut depth = 0i32;
    for (m, tok) in t.iter().enumerate().skip(k) {
        match tok {
            Tok::P('(' | '[' | '{') => depth += 1,
            Tok::P(')' | ']' | '}') => {
                depth -= 1;
                if depth < 0 {
                    return m;
                }
            }
            Tok::P(';') if depth == 0 => return m,
            _ => {}
        }
    }
    t.len().saturating_sub(1)
}

//! The items of a file the scanner needs: its functions, the parameters of each function and closure, and its let
//! statements.

use super::lex::Tok;
use super::tokens::Code;

/// A function with a body: its name, the span of the body, and whether the return type is text or an error.
pub(super) struct Func {
    pub name: String,
    pub start: usize,
    pub end: usize,
    pub texty: bool,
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

    /// The name of the innermost function around `k` (empty outside any).
    pub fn func_at(&self, k: usize) -> String {
        self.fns
            .iter()
            .filter(|f| f.start <= k && k <= f.end)
            .min_by_key(|f| f.end - f.start)
            .map(|f| f.name.clone())
            .unwrap_or_default()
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
    let func = Func {
        name: name.to_string(),
        start: body,
        end,
        texty,
    };
    let params = Params {
        start: body,
        end,
        names: fn_param_names(code, open, close),
    };
    Some((func, params))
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
        .unwrap_or(code.len() - 1);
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
    t.len() - 1
}

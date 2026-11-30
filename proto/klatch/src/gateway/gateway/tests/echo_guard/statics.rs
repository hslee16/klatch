//! The `&'static str` parameters (#1901), read closed: a parameter typed `&'static str` is text of the code only if
//! nothing can put another value in it. So it is exempt in a function only when EVERY occurrence of its name in the
//! body is a place the guard understands (the root of a sink argument whose calls take only safe arguments, or a field
//! label; a `&'static str` passed on to a callee that a sink reads is the root of a sink argument too). A binding or a
//! write anywhere (a `let`, a closure parameter, a match arm, a destructuring, `x = ..`, `&mut x`) revokes it for the
//! whole function. And a call of a function whose `&'static str` parameter a sink reads must pass a literal, a
//! constant, a tuple of those, or a parameter that is itself understood: a call, a variable, `leak` or `transmute` is
//! flagged at the call.

use super::items::{Func, Items};
use super::lex::Tok;
use super::rules::{calls_take_only_safe, is_const_path};
use super::sinks::Span;
use super::tokens::{Code, split_args};

pub(super) struct Statics<'a> {
    pub code: &'a Code,
    pub items: &'a Items,
    /// The spans of the sink calls: the arguments a sink reads.
    pub spans: &'a [Span],
}

/// The token range of each top-level argument between the brackets at `open` and `close`.
fn arg_ranges(code: &Code, open: usize, close: usize) -> Vec<(usize, usize)> {
    let (mut depth, mut start, mut out) = (0i32, open + 1, Vec::new());
    let end = close.min(code.len());
    for (k, tok) in code.t.iter().enumerate().take(end).skip(open + 1) {
        match tok {
            Tok::P('(' | '[' | '{') => depth += 1,
            Tok::P(')' | ']' | '}') => depth -= 1,
            Tok::P(',') if depth == 0 => {
                out.push((start, k));
                start = k + 1;
            }
            _ => {}
        }
    }
    if start < end {
        out.push((start, end));
    }
    out
}

impl Statics<'_> {
    /// Whether an argument of a sink at `k`, rooted in `root`, is text of the code: `root` is a `&'static str`
    /// parameter of the function around `k` that is understood everywhere in it (which includes that the sink
    /// argument calls nothing with a value that is not safe).
    pub fn exempts(&self, k: usize, root: &str) -> bool {
        self.items
            .fn_at(k)
            .is_some_and(|f| f.statics.iter().any(|n| n == root) && self.understood_all(f, root))
    }

    /// Whether every occurrence of `name` in the body of `f` is a place the guard understands. (The range reaches the
    /// closing brace of the body, which is no name; shortening it by one changes no result, so no case pins it.)
    fn understood_all(&self, f: &Func, name: &str) -> bool {
        (f.start..f.end)
            .filter(|&j| self.code.id(j) == Some(name))
            .all(|j| self.is_field_label(j) || self.is_sink_root(j))
    }

    /// Whether the occurrence at `j` is read by a sink as the root of an argument, `reason: why.into()` or `why.into()`.
    fn is_sink_root(&self, j: usize) -> bool {
        self.spans.iter().any(|&(a, b)| {
            arg_ranges(self.code, a, b)
                .into_iter()
                .any(|(s, e)| self.value_start(s) == j && calls_take_only_safe(&self.code.t[j..e]))
        })
    }

    /// The start of the value of the argument piece starting at `s`: past a field label `name:` and a `&`.
    fn value_start(&self, s: usize) -> usize {
        let code = self.code;
        let s = if code.id(s).is_some() && code.p(s + 1, ':') && !code.p(s + 2, ':') {
            s + 2
        } else {
            s
        };
        if code.p(s, '&') { s + 1 } else { s }
    }

    /// Whether the occurrence at `j` is the label of a struct field (`Refused { rule: .. }`), not a name that binds:
    /// it is followed by a single `:`, follows a `{` or a `,`, and the nearest enclosing token of its level is a `{`
    /// (a `|` there means a closure parameter list, a `(` a function or tuple pattern).
    fn is_field_label(&self, j: usize) -> bool {
        let code = self.code;
        code.p(j + 1, ':')
            && !code.p(j + 2, ':')
            && (code.prev_p(j, '{') || code.prev_p(j, ','))
            && self.enclosing(j) == Some('{')
    }

    /// The bracket or `|` that encloses the token at `j` on its own level, looking backwards.
    fn enclosing(&self, j: usize) -> Option<char> {
        let mut depth = 0i32;
        for m in (0..j).rev() {
            match &self.code.t[m] {
                Tok::P(')' | ']' | '}') => depth += 1,
                Tok::P(c @ ('(' | '[' | '{')) if depth == 0 => return Some(*c),
                Tok::P('(' | '[' | '{') => depth -= 1,
                Tok::P('|') if depth == 0 => return Some('|'),
                _ => {}
            }
        }
        None
    }

    /// The calls of functions with a `&'static str` parameter that a sink reads.
    fn calls(&self) -> impl Iterator<Item = Call<'_>> {
        (0..self.code.len()).filter_map(|k| self.call_at(k))
    }

    fn call_at(&self, k: usize) -> Option<Call<'_>> {
        let code = self.code;
        let name = code.id(k)?;
        if !code.p(k + 1, '(') || code.prev_id(k) == Some("fn") {
            return None;
        }
        let funcs: Vec<&Func> = self.items.fns.iter().filter(|f| f.name == name).collect();
        (!funcs.is_empty()).then(|| Call {
            at: k,
            funcs,
            args: arg_ranges(code, k + 1, code.close(k + 1)),
            owner: self,
        })
    }

    /// The arguments of calls that a `&'static str` parameter a sink reads makes unsafe: for each, its call and text.
    pub fn bad_arguments(&self) -> Vec<(usize, Vec<Tok>)> {
        let mut bad = Vec::new();
        for c in self.calls() {
            for (i, &(s, e)) in c.args.iter().enumerate() {
                let parts = c.parts(i);
                if parts.iter().any(|&p| p) && !self.acceptable(c.at, &self.code.t[s..e], &parts) {
                    bad.push((c.at, self.code.t[s..e].to_vec()));
                }
            }
        }
        bad
    }

    /// Whether the argument is text of the code for the parameter parts that are `&'static str`: a literal, a constant,
    /// a parameter understood everywhere, or for a tuple pattern a tuple of those.
    fn acceptable(&self, at: usize, arg: &[Tok], parts: &[bool]) -> bool {
        let arg = arg.strip_prefix(&[Tok::P('&')]).unwrap_or(arg);
        if let [single] = parts {
            return !single || self.is_static_value(at, arg);
        }
        let [Tok::P('('), inner @ .., Tok::P(')')] = arg else {
            return false;
        };
        let pieces = split_args(inner);
        pieces
            .iter()
            .zip(parts)
            .all(|(piece, &is_static)| !is_static || self.is_static_value(at, piece))
    }

    fn is_static_value(&self, at: usize, v: &[Tok]) -> bool {
        let v = v.strip_prefix(&[Tok::P('&')]).unwrap_or(v);
        match v {
            [Tok::Str(_)] => true,
            [Tok::Id(n)] if self.is_understood_static(at, n) => true,
            _ => is_const_path(v),
        }
    }

    /// Whether `n` is a `&'static str` parameter of the function around `at`, understood everywhere in it.
    fn is_understood_static(&self, at: usize, n: &str) -> bool {
        self.items
            .fn_at(at)
            .is_some_and(|f| f.statics.iter().any(|s| s == n) && self.understood_all(f, n))
    }

    /// Whether a sink reads the parameter `name` of `f`: one of its occurrences is the root of a sink argument.
    fn relied_on(&self, f: &Func, name: &str) -> bool {
        (f.start..f.end).any(|j| self.code.id(j) == Some(name) && self.is_sink_root(j))
    }
}

/// A call of a function with `&'static str` parameters.
struct Call<'a> {
    at: usize,
    funcs: Vec<&'a Func>,
    args: Vec<(usize, usize)>,
    owner: &'a Statics<'a>,
}

impl Call<'_> {
    /// For the argument at position `i`: whether each name its parameter binds is a `&'static str` a sink reads (one
    /// flag for a plain parameter, one per part for a tuple pattern), over every function of that name.
    fn parts(&self, i: usize) -> Vec<bool> {
        let mut parts: Vec<bool> = Vec::new();
        for f in &self.funcs {
            let Some(names) = f.params.get(i) else {
                continue;
            };
            for (m, n) in names.iter().enumerate() {
                let flag = f.statics.contains(n) && self.owner.relied_on(f, n);
                match parts.get_mut(m) {
                    Some(p) => *p |= flag,
                    None => parts.push(flag),
                }
            }
        }
        parts
    }
}

//! When a value converted to text in a sink is exempt: it is a parameter of the sink helper it is in, and the callers
//! of that helper are checked instead. That holds only for a private helper whose every call in the file passes, at
//! that parameter, a value the scan reads (#1843), and never for a parameter rebound before the sink (#1849).

use super::items::{Items, Let};
use super::lex::Tok;
use super::rules::{block_values, calls_take_only_safe, is_bare_conversion, is_safe};
use super::sinks::Span;
use super::tokens::{Code, split_args};

/// The code of a file and the names of its error helpers, to say whether a value is exempt.
pub(super) struct Exemption<'a> {
    pub code: &'a Code,
    pub items: &'a Items,
    /// The error constructors and the helpers that reach one (a helper that only panics is never exempt).
    pub helpers: &'a [String],
}

impl Exemption<'_> {
    /// Whether the value `arg` at `k` is exempt as a parameter of the error helper it is in.
    pub fn holds(&self, k: usize, arg: &[Tok]) -> bool {
        let arg = arg.strip_prefix(&[Tok::P('&')]).unwrap_or(arg);
        let Some(Tok::Id(root)) = arg.first() else {
            return false;
        };
        if self.is_static_param(k, root) && calls_take_only_safe(arg) {
            return true;
        }
        helpers(self.items)
            .filter(|h| h.holds(k) && self.helpers.iter().any(|n| n == h.name))
            .any(|h| self.exempts(&h, k, root))
    }

    /// Whether `root` is a parameter typed `&'static str` of the function around `k`, not bound or assigned again
    /// before `k`: text of the code, whoever calls the function and whatever its visibility (#1901). The caller checks
    /// that the argument mixes nothing else in.
    fn is_static_param(&self, k: usize, root: &str) -> bool {
        self.items.fn_at(k).is_some_and(|f| {
            f.statics.iter().any(|n| n == root) && !replaced(self.code, f.start, k, root)
        })
    }

    /// Whether the helper `h` exempts its parameter `root` at `k`: it is private, `root` is not rebound before `k`, and
    /// every call of `h` passes a value the scan reads at that parameter.
    fn exempts(&self, h: &Helper, k: usize, root: &str) -> bool {
        let checked = Checked {
            code: self.code,
            items: self.items,
        };
        let index = h
            .params
            .iter()
            .position(|names| names.iter().any(|n| n == root));
        index.is_some_and(|i| {
            !h.public && !rebinds(self.code, h.start, k, root) && checked.callers(h, i)
        })
    }
}

/// A function or a closure bound by a let that may be a sink helper: its name, span, visibility, its parameters by
/// position (a tuple pattern binds several names at one position), and the span they are in scope.
struct Helper<'a> {
    name: &'a str,
    start: usize,
    end: usize,
    public: bool,
    params: Vec<Vec<String>>,
    scope: Span,
}

impl Helper<'_> {
    /// Whether `k` is in the helper and in the scope of its parameters.
    fn holds(&self, k: usize) -> bool {
        let (a, b) = self.scope;
        self.start <= k && k <= self.end && a <= k && k <= b
    }
}

/// The functions and the closures bound by a let, as sink helper candidates.
fn helpers(items: &Items) -> impl Iterator<Item = Helper<'_>> {
    let fns = items.fns.iter().map(|f| Helper {
        name: &f.name,
        start: f.start,
        end: f.end,
        public: f.public,
        params: f.params.clone(),
        scope: (f.start, f.end),
    });
    let closures = items.closure_lets().filter_map(|l| {
        let p = items
            .params
            .iter()
            .find(|p| l.start < p.start && p.start <= l.end)?;
        Some(Helper {
            name: &l.name,
            start: l.start,
            end: l.end,
            public: false,
            params: p.names.iter().map(|n| vec![n.clone()]).collect(),
            scope: (p.start, p.end),
        })
    });
    fns.chain(closures)
}

/// Whether `root` is bound again in `(from, k)`: in a `let` or `for` pattern, or in a match arm pattern.
pub(super) fn rebinds(code: &Code, from: usize, k: usize, root: &str) -> bool {
    (from + 1..k)
        .any(|j| code.id(j) == Some(root) && (in_let_pattern(code, j) || in_arm_pattern(code, j)))
}

/// Whether `root` is bound again in `(from, k)` as `rebinds` reads it, or by a closure parameter (`|root|`,
/// `|root: &str|`), or assigned a value that is not safe (`root = member.leak()`).
fn replaced(code: &Code, from: usize, k: usize, root: &str) -> bool {
    rebinds(code, from, k, root)
        || (from + 1..k).any(|j| {
            code.id(j) == Some(root) && (in_closure_params(code, j) || assigned_unsafe(code, j))
        })
}

/// Whether the identifier at `j` is in the parameters `|a, b: T|` of a closure: the nearest `|` before it opens a
/// closure (it follows a `(`, a `,`, a `=` or `move`; the `|` that closes one follows a name, a type or a pattern).
fn in_closure_params(code: &Code, j: usize) -> bool {
    (0..j).rev().find(|&m| code.p(m, '|')).is_some_and(|open| {
        code.prev_p(open, '(')
            || code.prev_p(open, ',')
            || code.prev_p(open, '=')
            || code.prev_id(open) == Some("move")
    })
}

/// Whether the identifier at `j` is assigned (`name = value;`) a value that is not safe. (A `name =>` is a match arm
/// binding, which `rebinds` has read already, so excluding it changes no result; no case pins it.)
fn assigned_unsafe(code: &Code, j: usize) -> bool {
    let assigns = code.p(j + 1, '=') && !code.p(j + 2, '=') && !code.p(j + 2, '>');
    let end = code.find(j, |m| code.p(m, ';')).unwrap_or(code.len());
    assigns && !is_safe(code.t.get(j + 2..end).unwrap_or(&[]))
}

/// Whether the identifier at `j` stands in the pattern of a `let`, `if let`, `while let` or `for`.
fn in_let_pattern(code: &Code, j: usize) -> bool {
    let binder = |m: usize| matches!(code.id(m), Some("let" | "for"));
    let pattern = |m: usize| {
        code.id(m) != Some("in")
            && matches!(
                &code.t[m],
                Tok::Id(_) | Tok::P('(' | ')' | ',' | '&' | '{' | '.' | ':')
            )
    };
    (0..j)
        .rev()
        .take(32)
        .find(|&m| !pattern(m) || binder(m))
        .is_some_and(binder)
}

/// Whether the identifier at `j` stands in a match arm pattern: a `=>` follows before any `;`, block, other `=`, or a
/// `,` outside the pattern's brackets.
fn in_arm_pattern(code: &Code, j: usize) -> bool {
    let mut depth = 0i32;
    for m in j + 1..code.len() {
        match &code.t[m] {
            Tok::P('(' | '[') => depth += 1,
            Tok::P(')' | ']') => depth -= 1,
            Tok::P(',') if depth < 0 => return false,
            Tok::P('=') => return code.p(m + 1, '>'),
            Tok::P(';' | '{' | '}') => return false,
            _ => {}
        }
    }
    false
}

/// The calls of a sink helper, read to see whether its callers are checked.
struct Checked<'a> {
    code: &'a Code,
    items: &'a Items,
}

impl Checked<'_> {
    /// Whether the helper has a call in the file, is used nowhere else (a function pointer reaches it from callers
    /// that are not read, #1873) and every call passes, at parameter `index`, a value the scan reads.
    fn callers(&self, h: &Helper, index: usize) -> bool {
        let code = self.code;
        let uses: Vec<usize> = (0..code.len())
            .filter(|&j| code.id(j) == Some(h.name) && !is_definition(code, j))
            .filter(|&j| !(h.start <= j && j <= h.end))
            .filter(|&j| !is_field(code, j))
            .collect();
        let called = |j: usize| code.p(j + 1, '(');
        !uses.is_empty()
            && uses.iter().all(|&j| called(j))
            && uses.iter().all(|&j| self.passes_read_value(j, index))
    }

    /// Whether the call at `j` passes, at `index`, a value the scan reads.
    fn passes_read_value(&self, j: usize, index: usize) -> bool {
        let close = self.code.close(j + 1);
        let args = split_args(self.code.inner(j + 1, close));
        args.get(index)
            .is_some_and(|arg| self.is_read_value(j, arg))
    }

    /// Whether a value passed by the call at `j` is one the scan reads: a safe value, a format, a conversion (found at
    /// the call), each part of a tuple, or a name bound by a let before the call in the same function whose own value
    /// is read there (`let m = name; refuse(m)` is not, #1873).
    fn is_read_value(&self, j: usize, arg: &[Tok]) -> bool {
        let arg = arg.strip_prefix(&[Tok::P('&')]).unwrap_or(arg);
        if let [Tok::P('('), inner @ .., Tok::P(')')] = arg
            && !inner.is_empty()
        {
            return split_args(inner)
                .iter()
                .all(|part| self.is_read_value(j, part));
        }
        let values: Vec<&[Tok]> = block_values(arg).collect();
        if !values.is_empty() {
            return values.iter().all(|v| self.is_read_value(j, v));
        }
        let formats = arg.iter().any(|x| matches!(x, Tok::Id(m) if m == "format"));
        formats || is_safe(arg) || is_bare_conversion(arg) || self.let_value_is_read(j, arg)
    }

    /// Whether `arg` is a plain name bound by a let before `j` in the same function whose value is read.
    fn let_value_is_read(&self, j: usize, arg: &[Tok]) -> bool {
        let [Tok::Id(x)] = arg else {
            return false;
        };
        let f = self.items.fn_start_at(j);
        self.items
            .lets
            .iter()
            .filter(|l| l.name == *x && l.start < j && self.items.fn_start_at(l.start) == f)
            .any(|l| {
                let init = self.let_init(l);
                !init.is_empty() && self.is_read_value(l.start, init)
            })
    }

    /// The tokens a let binds its name to: after its first `=`.
    fn let_init(&self, l: &Let) -> &[Tok] {
        let_init(self.code, l)
    }
}

/// The tokens a let binds its name to: after its first `=`. (The `==` and `=>` checks guard a pattern or a type that
/// holds one before the binding, which no let does today; removing them changes no result, so no case pins them.)
pub(super) fn let_init<'a>(code: &'a Code, l: &Let) -> &'a [Tok] {
    let eq =
        (l.start..l.end).find(|&m| code.p(m, '=') && !code.p(m + 1, '=') && !code.p(m + 1, '>'));
    eq.map_or(&[], |e| code.t.get(e + 1..l.end).unwrap_or(&[]))
}

/// Whether the identifier at `j` is a field, not the function: `o.refuse`, `Opts { refuse: true }`, `refuse: bool`.
fn is_field(code: &Code, j: usize) -> bool {
    (code.prev_p(j, '.') && !code.p(j + 1, '('))
        || (code.p(j + 1, ':') && !code.p(j + 2, ':') && !code.prev_p(j, ':'))
}

/// Whether the identifier at `j` defines a function or a let binding.
fn is_definition(code: &Code, j: usize) -> bool {
    matches!(code.prev_id(j), Some("fn" | "let" | "mut"))
}

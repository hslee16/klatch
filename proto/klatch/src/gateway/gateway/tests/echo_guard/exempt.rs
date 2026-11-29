//! When a value converted to text in a sink is exempt: it is a parameter of the sink helper it is in, and the callers
//! of that helper are checked instead. That holds only for a private helper whose every call in the file passes, at
//! that parameter, a value the scan reads (#1843), and never for a parameter rebound before the sink (#1849).

use super::items::Items;
use super::lex::Tok;
use super::rules::{is_bare_conversion, is_safe};
use super::sinks::Span;
use super::tokens::{Code, split_args};

/// Whether the value `arg` at `k` is exempt as a parameter of the sink helper it is in; `is_sink` says which names
/// are sinks.
pub(super) fn is_exempt_param(
    code: &Code,
    items: &Items,
    is_sink: impl Fn(&str) -> bool,
    k: usize,
    arg: &[Tok],
) -> bool {
    let arg = arg.strip_prefix(&[Tok::P('&')]).unwrap_or(arg);
    let Some(Tok::Id(root)) = arg.first() else {
        return false;
    };
    let checked = Checked { code, items };
    helpers(items)
        .filter(|h| h.holds(k) && is_sink(h.name))
        .any(|h| {
            let index = h.params.iter().position(|names| names.contains(root));
            index.is_some_and(|i| {
                !h.public && !rebinds(code, h.start, k, root) && checked.callers(&h, i)
            })
        })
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
fn rebinds(code: &Code, from: usize, k: usize, root: &str) -> bool {
    (from + 1..k)
        .any(|j| code.id(j) == Some(root) && (in_let_pattern(code, j) || in_arm_pattern(code, j)))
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
    /// Whether the helper has a call in the file and every call passes, at parameter `index`, a value the scan reads.
    fn callers(&self, h: &Helper, index: usize) -> bool {
        let code = self.code;
        let calls: Vec<usize> = (0..code.len())
            .filter(|&j| code.id(j) == Some(h.name) && code.prev_id(j) != Some("fn"))
            .filter(|&j| code.p(j + 1, '(') && !(h.start <= j && j <= h.end))
            .collect();
        !calls.is_empty() && calls.iter().all(|&j| self.passes_read_value(j, index))
    }

    /// Whether the call at `j` passes, at `index`, a value the scan reads (each part of a tuple, if it is one).
    fn passes_read_value(&self, j: usize, index: usize) -> bool {
        let close = self.code.close(j + 1);
        let args = split_args(self.code.inner(j + 1, close));
        args.get(index).is_some_and(|arg| match arg {
            [Tok::P('('), inner @ .., Tok::P(')')] if !inner.is_empty() => split_args(inner)
                .iter()
                .all(|part| self.is_read_value(j, part)),
            _ => self.is_read_value(j, arg),
        })
    }

    /// Whether a value passed by the call at `j` is one the scan reads: a safe value, a format, a conversion (found at
    /// the call), or a name bound by a let before the call in the same function (its formats are read).
    fn is_read_value(&self, j: usize, arg: &[Tok]) -> bool {
        let arg = arg.strip_prefix(&[Tok::P('&')]).unwrap_or(arg);
        let formats = arg.iter().any(|x| matches!(x, Tok::Id(m) if m == "format"));
        let f = self.items.fn_start_at(j);
        let let_bound = matches!(arg, [Tok::Id(x)] if self.items.lets.iter().any(|l| {
            l.name == *x && l.start < j && self.items.fn_start_at(l.start) == f
        }));
        is_safe(arg) || formats || is_bare_conversion(arg) || let_bound
    }
}

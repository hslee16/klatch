//! Where error text is made in one file: the names of the sinks (the constructors and the helpers that reach them),
//! the spans of their calls, the functions whose returned text a sink reads, the Display impls, and the names a sink
//! reads.

use std::collections::BTreeSet;

use super::exempt::let_init;
use super::items::{Func, Items, Let};
use super::lex::Tok;
use super::rules::{PANIC_SINKS, SINKS, always_a_sink, always_a_sink_in_cli, makes_an_error};
use super::tokens::{Code, split_args};

pub(super) type Span = (usize, usize);

pub(super) struct Sinks {
    /// The error constructors and the helpers whose own parameter reaches one of them (not a panic): the helpers
    /// whose callers may be checked instead.
    pub error_names: Vec<String>,
    /// The token spans of the sink calls, the reason of a refusal and the fields of a conflict.
    pub spans: Vec<Span>,
    /// The bodies of the functions that return the text of an error a sink reads.
    pub bodies: Vec<Span>,
    /// The bodies of the Display impls: text a person reads.
    pub displays: Vec<Span>,
    /// The identifiers inside the sink spans.
    pub read: BTreeSet<String>,
    /// The let statements whose plain name a sink reads, directly or through other such lets, in the same function
    /// (`let a = format!(..); let b = a; Err(Error::Invalid(b))`, #1849).
    pub reached: Vec<Span>,
}

impl Sinks {
    pub fn find(code: &Code, items: &Items, cli: bool) -> Sinks {
        let finder = Finder { code, items };
        let always = if cli {
            always_a_sink_in_cli
        } else {
            always_a_sink
        };
        let names = finder.sink_names(&[SINKS, PANIC_SINKS].concat(), always);
        let error_names = finder.sink_names(SINKS, makes_an_error);
        let spans = sink_spans(code, &names);
        let bodies = finder.body_spans(&error_names, &spans);
        let read = spans
            .iter()
            .flat_map(|&(a, b)| code.ids_in(a, b))
            .map(str::to_string)
            .collect();
        let reached = reached_lets(code, items, &spans);
        Sinks {
            reached,
            error_names,
            displays: display_spans(code),
            spans,
            bodies,
            read,
        }
    }

    /// Whether `name`, at `k`, is the name of a let statement a sink reads through other lets of its function.
    pub fn reached_name(&self, items: &Items, name: &str, k: usize) -> bool {
        let f = items.fn_start_at(k);
        items.lets.iter().any(|l| {
            l.name == name
                && self.reached.contains(&(l.start, l.end))
                && items.fn_start_at(l.start) == f
        })
    }
}

/// The code and items of the file, to read the sinks from.
struct Finder<'a> {
    code: &'a Code,
    items: &'a Items,
}

impl Finder<'_> {
    /// The sink names: the `base` constructors, and the helpers whose own parameter reaches one of them or a format
    /// macro `is_macro` takes (`fn refuse(why: String) -> Error { Error::Invalid(why) }`), to a fixed point.
    fn sink_names(&self, base: &[&str], is_macro: fn(&str) -> bool) -> Vec<String> {
        let mut names: Vec<String> = base.iter().map(|s| s.to_string()).collect();
        let helpers: Vec<(&String, usize, usize)> = self
            .items
            .fns
            .iter()
            .map(|f| (&f.name, f.start, f.end))
            .chain(self.items.closure_lets().map(|l| (&l.name, l.start, l.end)))
            .collect();
        loop {
            let mut grew = false;
            for &(name, a, b) in &helpers {
                if !names.contains(name) && self.flows((a, b), &names, is_macro) {
                    names.push(name.clone());
                    grew = true;
                }
            }
            // a constructor or helper bound to a name: `let e = Error::Invalid; e(member)` (#1918)
            for l in &self.items.lets {
                if !names.contains(&l.name) && path_to_one_of(let_init(self.code, l), &names) {
                    names.push(l.name.clone());
                    grew = true;
                }
            }
            if !grew {
                return names;
            }
        }
    }

    /// Whether a parameter of a function or closure starting in `a..=b` reaches a sink call in `a..b`.
    fn flows(&self, (a, b): Span, names: &[String], is_macro: fn(&str) -> bool) -> bool {
        let params = self.items.params_within(a, b);
        if params.is_empty() {
            return false;
        }
        let is_param = |x: &str| params.iter().any(|q| q.as_str() == x);
        (a..b)
            .filter_map(|k| sink_args_at(self.code, k, names, is_macro))
            .any(|(s, e)| self.code.ids_in(s, e).any(is_param))
    }

    /// The bodies of the functions that return the text of an error and that a sink (or such a body) calls, to a
    /// fixed point.
    fn body_spans(&self, names: &[String], spans: &[Span]) -> Vec<Span> {
        let mut bodies: Vec<Span> = Vec::new();
        loop {
            let mut grew = false;
            for f in &self.items.fns {
                let candidate =
                    f.texty && !names.contains(&f.name) && !bodies.contains(&(f.start, f.end));
                if candidate
                    && spans
                        .iter()
                        .chain(&bodies)
                        .any(|&s| calls_from(self.code, f, s))
                {
                    bodies.push((f.start, f.end));
                    grew = true;
                }
            }
            if !grew {
                return bodies;
            }
        }
    }
}

/// Whether `span` calls the function `f` somewhere outside `f`'s own body.
fn calls_from(code: &Code, f: &Func, (s, e): Span) -> bool {
    let outside = |k: usize| !(f.start <= k && k <= f.end);
    (s..e).any(|k| code.id(k) == Some(f.name.as_str()) && code.p(k + 1, '(') && outside(k))
}

/// Whether the identifier `n` at `k` calls a sink helper: a known name followed by `(`, not its definition, not `Err`.
fn is_helper_call(code: &Code, k: usize, n: &str, names: &[String]) -> bool {
    let called = code.p(k + 1, '(') && code.prev_id(k) != Some("fn");
    called && n != "Err" && names.iter().any(|x| x == n)
}

/// The span of the arguments of a sink at `k`: a call of a sink name (not its definition and not `Err`), a `Refused`
/// or `Conflict` struct, or a format macro `is_macro` takes.
fn sink_args_at(
    code: &Code,
    k: usize,
    names: &[String],
    is_macro: fn(&str) -> bool,
) -> Option<Span> {
    match code.id(k)? {
        n if is_helper_call(code, k, n, names) => code.call_at(k),
        "Refused" | "Conflict" => struct_at(code, k),
        m if code.p(k + 1, '!') && is_macro(m) => Some((k + 2, code.close(k + 2))),
        _ => None,
    }
}

/// The braces of a struct literal whose name is at `k`.
fn struct_at(code: &Code, k: usize) -> Option<Span> {
    code.p(k + 1, '{').then(|| (k + 1, code.close(k + 1)))
}

/// The span of a sink at `k`: a call of a sink name, a `Refused` that sets a `reason`, or a `Conflict`.
fn sink_span_at(code: &Code, k: usize, names: &[String]) -> Vec<Span> {
    let Some(name) = code.id(k) else {
        return Vec::new();
    };
    let call = (names.iter().any(|x| x == name) && code.prev_id(k) != Some("fn"))
        .then(|| code.call_at(k))
        .flatten();
    let structure = match name {
        "Refused" => struct_at(code, k).filter(|&(open, _)| has_reason_field(code, open)),
        "Conflict" => struct_at(code, k),
        _ => None,
    };
    call.into_iter().chain(structure).collect()
}

/// The spans of the sink calls, the reason of a refusal, and the text fields of a conflict.
fn sink_spans(code: &Code, names: &[String]) -> Vec<Span> {
    (0..code.len())
        .flat_map(|k| sink_span_at(code, k, names))
        .collect()
}

/// Whether the struct literal opened at `open` sets a `reason`.
fn has_reason_field(code: &Code, open: usize) -> bool {
    let end = code.close(open);
    split_args(code.inner(open, end))
        .iter()
        .any(|piece| piece.first() == Some(&Tok::Id("reason".into())))
}

/// The bodies of the impls of Display.
fn display_spans(code: &Code) -> Vec<Span> {
    (0..code.len())
        .filter(|&k| code.id(k) == Some("impl"))
        .filter_map(|k| {
            let open = code.find(k, |j| code.p(j, '{') || code.p(j, ';'))?;
            let is_display = code.p(open, '{') && code.ids_in(k, open).any(|x| x == "Display");
            is_display.then(|| (open, code.close(open)))
        })
        .collect()
}

/// The let statements a sink reads through lets in the same function, to a fixed point: a let that binds a plain name
/// is reached when a sink span, or a let already reached, reads that name after it in the same function.
fn reached_lets(code: &Code, items: &Items, spans: &[Span]) -> Vec<Span> {
    let mut reading: Vec<Span> = spans.to_vec();
    let mut reached: Vec<Span> = Vec::new();
    loop {
        let mut grew = false;
        for l in items.lets.iter().filter(|l| binds_a_name(code, l)) {
            let span = (l.start, l.end);
            if reached.contains(&span) {
                continue;
            }
            let f = items.fn_start_at(l.start);
            let reads_it =
                |j: usize| j > l.end && code.id(j) == Some(&l.name) && items.fn_start_at(j) == f;
            if reading.iter().any(|&(a, b)| (a..b).any(reads_it)) {
                reached.push(span);
                reading.push(span);
                grew = true;
            }
        }
        if !grew {
            return reached;
        }
    }
}

/// Whether the let binds a plain name: `let [mut] name` followed by `=`, `:` or `;`.
fn binds_a_name(code: &Code, l: &Let) -> bool {
    let at = (l.start..l.end).find(|&j| code.id(j) == Some(l.name.as_str()));
    at.is_some_and(|j| {
        code.p(j + 1, '=') || code.p(j + 1, ';') || (code.p(j + 1, ':') && !code.p(j + 2, ':'))
    })
}

/// Whether the tokens are a path of identifiers (`Error::Invalid`, `crate::domain::Error::Invalid`) ending in a sink name.
fn path_to_one_of(init: &[Tok], names: &[String]) -> bool {
    let Some(Tok::Id(last)) = init.last() else {
        return false;
    };
    let path = init.iter().enumerate().all(|(k, t)| match t {
        Tok::Id(_) => k % 3 == 0,
        Tok::P(':') => k % 3 != 0,
        _ => false,
    });
    path && init.len() % 3 == 1 && names.contains(last)
}

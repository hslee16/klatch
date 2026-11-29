//! Where error text is made in one file: the names of the sinks (the constructors and the helpers that reach them),
//! the spans of their calls, the functions whose returned text a sink reads, the Display impls, and the names a sink
//! reads.

use std::collections::BTreeSet;

use super::items::{Func, Items};
use super::lex::Tok;
use super::rules::SINKS;
use super::tokens::{Code, split_args};

pub(super) type Span = (usize, usize);

pub(super) struct Sinks {
    /// The constructors and the helpers whose own parameter reaches one of them.
    pub names: Vec<String>,
    /// The token spans of the sink calls, the reason of a refusal and the fields of a conflict.
    pub spans: Vec<Span>,
    /// The bodies of the functions that return the text of an error a sink reads.
    pub bodies: Vec<Span>,
    /// The bodies of the Display impls: text a person reads.
    pub displays: Vec<Span>,
    /// The identifiers inside the sink spans.
    pub read: BTreeSet<String>,
}

impl Sinks {
    pub fn find(code: &Code, items: &Items) -> Sinks {
        let finder = Finder { code, items };
        let names = finder.sink_names();
        let spans = sink_spans(code, &names);
        let bodies = finder.body_spans(&names, &spans);
        let read = spans
            .iter()
            .flat_map(|&(a, b)| code.ids_in(a, b))
            .map(str::to_string)
            .collect();
        Sinks {
            names,
            displays: display_spans(code),
            spans,
            bodies,
            read,
        }
    }

    fn is_sink(&self, name: &str) -> bool {
        self.names.iter().any(|x| x == name)
    }

    /// Whether the value at `k` is a parameter of the sink helper it is in: the helper is a sink, so its callers are
    /// checked instead.
    pub fn is_param_of_sink_helper(&self, items: &Items, k: usize, arg: &[Tok]) -> bool {
        let Some(Tok::Id(root)) = arg.first() else {
            return false;
        };
        let around =
            |start: usize, end: usize, name: &str| start <= k && k <= end && self.is_sink(name);
        let fn_starts = items
            .fns
            .iter()
            .filter(|f| around(f.start, f.end, &f.name))
            .map(|f| f.start);
        let let_starts = items
            .closure_lets()
            .filter(|l| around(l.start, l.end, &l.name))
            .map(|l| l.start);
        fn_starts.chain(let_starts).any(|start| {
            items
                .params
                .iter()
                .any(|p| p.start >= start && p.start <= k && k <= p.end && p.names.contains(root))
        })
    }
}

/// The code and items of the file, to read the sinks from.
struct Finder<'a> {
    code: &'a Code,
    items: &'a Items,
}

impl Finder<'_> {
    /// The sink names: the constructors, and the helpers whose own parameter reaches one of them
    /// (`fn refuse(why: String) -> Error { Error::Invalid(why) }`), to a fixed point.
    fn sink_names(&self) -> Vec<String> {
        let mut names: Vec<String> = SINKS.iter().map(|s| s.to_string()).collect();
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
                if !names.contains(name) && self.flows((a, b), &names) {
                    names.push(name.clone());
                    grew = true;
                }
            }
            if !grew {
                return names;
            }
        }
    }

    /// Whether a parameter of a function or closure starting in `a..=b` reaches a sink call in `a..b`.
    fn flows(&self, (a, b): Span, names: &[String]) -> bool {
        let params = self.items.params_within(a, b);
        if params.is_empty() {
            return false;
        }
        let is_param = |x: &str| params.iter().any(|q| q.as_str() == x);
        (a..b)
            .filter_map(|k| sink_args_at(self.code, k, names))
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
/// or `Conflict` struct, or a `bail!` or `anyhow!`.
fn sink_args_at(code: &Code, k: usize, names: &[String]) -> Option<Span> {
    match code.id(k)? {
        n if is_helper_call(code, k, n, names) => code.call_at(k),
        "Refused" | "Conflict" => struct_at(code, k),
        "bail" | "anyhow" if code.p(k + 1, '!') => Some((k + 2, code.close(k + 2))),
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
    split_args(&code.t[open + 1..end])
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

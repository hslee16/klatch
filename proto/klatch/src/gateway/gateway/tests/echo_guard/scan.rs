//! The scan of one file: the format strings that reach an error text, a `push_str` into a message a sink reads, and
//! the arguments of a sink that concatenate or convert a value with no format string.

use super::exempt::{Exemption, rebinds};
use super::items::Items;
use super::lex::Tok;
use super::rules::{
    Echo, FORMAT_MACROS, MOVING_SINKS, NON_TEXT_FIELDS, SHOWN, always_a_sink, field_and_value,
    holds_only_format_args, is_bare_conversion, is_safe, placeholder_values, template_index,
};
use super::sinks::{Sinks, Span};
use super::tokens::{Code, split_args};

/// The raw echoes in the source of one file.
pub(super) fn raw_echoes(file: &str, src: &str) -> Vec<Echo> {
    let code = Code::read(src);
    let items = Items::read(&code);
    let sinks = Sinks::find(&code, &items);
    let scan = Scan {
        file,
        code: &code,
        items: &items,
        sinks: &sinks,
        in_error_file: file.ends_with("domain/error.rs"),
    };
    let mut found = Vec::new();
    let formats = scan.format_echoes(&mut found);
    scan.push_str_echoes(&formats, &mut found);
    scan.sink_echoes(&formats, &mut found);
    scan.shadow_echoes(&mut found);
    found.sort_by(|x, y| (&x.func, &x.template, &x.arg).cmp(&(&y.func, &y.template, &y.arg)));
    found.dedup();
    found
}

struct Scan<'a> {
    file: &'a str,
    code: &'a Code,
    items: &'a Items,
    sinks: &'a Sinks,
    in_error_file: bool,
}

/// Whether `k` is strictly inside one of the spans.
fn strictly_in(spans: &[Span], k: usize) -> bool {
    spans.iter().any(|&(a, b)| a < k && k < b)
}

impl Scan<'_> {
    fn echo(&self, at: usize, template: &str, arg: &[Tok]) -> Echo {
        Echo::new(self.file, self.items.func_at(at), template, arg)
    }

    /// The format macro at `k` (`format!(..)`, `write![..]`, `bail!{..}`): its name and the span of its group.
    fn format_macro_at(&self, k: usize) -> Option<(&str, Span)> {
        let m = self.code.id(k).filter(|m| FORMAT_MACROS.contains(m))?;
        let opens = ['(', '[', '{'].iter().any(|&c| self.code.p(k + 2, c));
        (self.code.p(k + 1, '!') && opens).then(|| (m, (k + 2, self.code.close(k + 2))))
    }

    /// Whether a format macro `m` at `k` makes error text: in `domain/error.rs`, a `bail!`, `anyhow!`, `panic!` or
    /// `assert!` (and their kin), or one that stands where text reaches a sink.
    fn reaches_a_sink(&self, m: &str, k: usize) -> bool {
        self.in_error_file || always_a_sink(m) || self.in_sink_text(k)
    }

    /// Whether `k` is inside a sink, a body a sink reads, a Display impl, a let statement whose name a sink reads, or
    /// a let a sink reads through other lets.
    fn in_sink_text(&self, k: usize) -> bool {
        let sinks = self.sinks;
        [&sinks.spans, &sinks.bodies, &sinks.displays, &sinks.reached]
            .iter()
            .any(|spans| strictly_in(spans, k))
            || self
                .items
                .lets
                .iter()
                .any(|l| l.start < k && k < l.end && sinks.read.contains(&l.name))
    }

    /// Every placeholder of a format string that reaches a sink with a value that is not safe. Returns the spans of
    /// the format macros read whose arguments are all format arguments, which the other passes leave to this one (a
    /// `+` in the condition of an `assert!` is not read here, so the concatenation pass still reads it).
    fn format_echoes(&self, found: &mut Vec<Echo>) -> Vec<Span> {
        let mut seen = Vec::new();
        for k in 0..self.code.len() {
            let Some((m, (open, end))) = self.format_macro_at(k) else {
                continue;
            };
            if !self.reaches_a_sink(m, k) {
                continue;
            }
            let args = split_args(self.code.inner(open, end));
            // write!(f, "..", args): the first piece is the writer; assert!(cond, "..", args): the condition
            let first = template_index(m);
            let Some(Tok::Str(template)) = args.get(first).and_then(|a| a.first()) else {
                continue;
            };
            for arg in placeholder_values(template, &args[first + 1..]) {
                if !is_safe(&arg) {
                    found.push(self.echo(k, template, &arg));
                }
            }
            if holds_only_format_args(m) {
                seen.push((k, end));
            }
        }
        seen
    }

    /// The receiver of a `recv.push_str(..)` whose name is at `k`.
    fn push_str_receiver(&self, k: usize) -> Option<&str> {
        let code = self.code;
        let call = code.id(k) == Some("push_str") && code.p(k + 1, '(') && code.p(k - 1, '.');
        call.then(|| code.id(k - 2)).flatten()
    }

    /// A `push_str` of a value into a message that a sink reads, outside any format macro.
    fn push_str_echoes(&self, formats: &[Span], found: &mut Vec<Echo>) {
        for k in 2..self.code.len() {
            let into_a_message = self.push_str_receiver(k).is_some_and(|r| {
                self.sinks.read.contains(r) || self.sinks.reached_name(self.items, r, k)
            });
            if !into_a_message {
                continue;
            }
            let arg = self.code.inner(k + 1, self.code.close(k + 1));
            if !is_safe(arg) && !covers(formats, k) {
                found.push(self.echo(k, "<push_str>", arg));
            }
        }
    }

    /// In each sink: a concatenation (`+` outside any format macro), and an argument that is a value turned into text
    /// with no format macro.
    fn sink_echoes(&self, formats: &[Span], found: &mut Vec<Echo>) {
        for &(a, b) in &self.sinks.spans {
            let inner = self.code.inner(a, b);
            if self.concatenates(formats, (a, b)) {
                found.push(self.echo(a, "<concatenation>", inner));
            }
            let values = split_args(inner).into_iter().filter_map(text_value);
            for value in values {
                if self.is_raw_conversion(a, value) {
                    found.push(self.echo(a, "<expression>", value));
                } else if self.is_moved_value(a, value) {
                    found.push(self.echo(a, "<moved>", value));
                }
            }
        }
    }

    /// Whether the sink in `(a, b)` holds a `+` outside any format macro (and is not empty).
    fn concatenates(&self, formats: &[Span], (a, b): Span) -> bool {
        let plus = (a + 1..b).any(|k| self.code.t[k] == Tok::P('+') && !covers(formats, k));
        plus && a + 1 < b
    }

    /// Whether a sink argument (in the sink opened at `a`) converts a value to text, and the value is not a parameter
    /// of the sink helper it is in.
    fn is_raw_conversion(&self, a: usize, value: &[Tok]) -> bool {
        let exemption = Exemption {
            code: self.code,
            items: self.items,
            helpers: &self.sinks.error_names,
        };
        is_bare_conversion(value) && !exemption.holds(a, value)
    }

    /// Whether a sink argument (in the constructor opened at `a`) moves a value into the text
    /// with no conversion: a bare field path (`req.member`), or a bare `String` parameter of a public function, whose callers
    /// in other files are not read (#1870). A private helper's parameter is read at its callers instead.
    fn is_moved_value(&self, a: usize, value: &[Tok]) -> bool {
        let moving = self
            .code
            .prev_id(a)
            .is_some_and(|s| MOVING_SINKS.contains(&s));
        if !moving || is_safe(value) {
            return false;
        }
        let field_path = value.len() > 2
            && value.iter().enumerate().all(|(k, t)| match t {
                Tok::Id(_) => k % 2 == 0,
                Tok::P('.') => k % 2 == 1,
                _ => false,
            })
            && matches!(value.last(), Some(Tok::Id(_)));
        let [Tok::Id(name)] = value else {
            return field_path;
        };
        self.items.fns.iter().any(|f| {
            f.public
                && f.start <= a
                && a <= f.end
                && f.owned.contains(name)
                && !rebinds(self.code, f.start, a, name)
        })
    }

    /// A local definition of `shown` (or `shown_path`, `audit_target`) that the file calls, by name or by path: a call of it
    /// would count as shown although it is not the real one (#1849).
    fn shadow_echoes(&self, found: &mut Vec<Echo>) {
        let code = self.code;
        for name in SHOWN {
            let shadowing = (0..code.len())
                .filter(|&k| code.id(k) == Some(name) && defines(code, k))
                .find(|&k| {
                    let (from, to) = scope_of(code, k);
                    (from..to).any(|j| code.id(j) == Some(name) && calls_by_name(code, j))
                });
            if let Some(k) = shadowing {
                found.push(self.echo(k, "<shadows shown>", &[Tok::Id(name.to_string())]));
            }
        }
    }
}

/// The value of a sink argument that may be text: the argument itself, or the value of a struct field that is not
/// one of the fields that hold no text.
fn text_value(piece: &[Tok]) -> Option<&[Tok]> {
    match field_and_value(piece) {
        (Some(f), _) if NON_TEXT_FIELDS.contains(&f) => None,
        (_, value) => Some(value),
    }
}

/// Whether `k` is inside (or at the edge of) one of the format macro spans.
fn covers(formats: &[Span], k: usize) -> bool {
    formats.iter().any(|&(s, e)| s <= k && k <= e)
}

/// Whether the name at `k` is defined there: a `fn`, a `let`, a `static` or `const`, or an import renamed to it.
fn defines(code: &Code, k: usize) -> bool {
    matches!(
        code.prev_id(k),
        Some("fn" | "let" | "mut" | "as" | "static" | "const")
    )
}

/// Whether the name at `k` is called, by itself or by a path (`shown(..)`, `self::shown(..)`, `fake::shown(..)`,
/// `Self::shown(..)`; not `x.shown(..)`) and is not a definition (#1873).
fn calls_by_name(code: &Code, k: usize) -> bool {
    code.p(k + 1, '(') && !code.prev_p(k, '.') && code.prev_id(k) != Some("fn")
}

/// Where a name defined at `k` is in scope: after its let statement to the end of the block it is in, or the whole
/// file for an item or an import.
fn scope_of(code: &Code, k: usize) -> Span {
    if !matches!(code.prev_id(k), Some("let" | "mut")) {
        return (0, code.len());
    }
    let mut depth = 0i32;
    let mut after = None;
    for (j, tok) in code.t.iter().enumerate().skip(k) {
        match tok {
            Tok::P('(' | '[' | '{') => depth += 1,
            Tok::P(')' | ']' | '}') if depth == 0 => return (after.unwrap_or(j), j),
            Tok::P(')' | ']' | '}') => depth -= 1,
            Tok::P(';') if depth == 0 && after.is_none() => after = Some(j),
            _ => {}
        }
    }
    (after.unwrap_or(code.len()), code.len())
}

//! The scan of one file: the format strings that reach an error text, a `push_str` into a message a sink reads, and
//! the arguments of a sink that concatenate or convert a value with no format string.

use super::items::Items;
use super::lex::Tok;
use super::rules::{
    Echo, FORMAT_MACROS, NON_TEXT_FIELDS, field_and_value, is_bare_conversion, is_safe,
    placeholder_values,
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

    /// Whether a format macro `m` at `k` makes error text: in `domain/error.rs`, a `bail!` or `anyhow!`, inside a sink,
    /// a body a sink reads or a Display impl, or in a let statement whose name a sink reads.
    fn reaches_a_sink(&self, m: &str, k: usize) -> bool {
        self.in_error_file
            || matches!(m, "bail" | "anyhow")
            || strictly_in(&self.sinks.spans, k)
            || strictly_in(&self.sinks.bodies, k)
            || strictly_in(&self.sinks.displays, k)
            || self
                .items
                .lets
                .iter()
                .any(|l| l.start < k && k < l.end && self.sinks.read.contains(&l.name))
    }

    /// Every placeholder of a format string that reaches a sink with a value that is not safe. Returns the spans of
    /// the format macros read, which the other passes leave to this one.
    fn format_echoes(&self, found: &mut Vec<Echo>) -> Vec<Span> {
        let mut seen = Vec::new();
        for k in 0..self.code.len() {
            let Some((m, (open, end))) = self.format_macro_at(k) else {
                continue;
            };
            if !self.reaches_a_sink(m, k) {
                continue;
            }
            let args = split_args(&self.code.t[open + 1..end]);
            // write!(f, "..", args): the first piece is the writer
            let first = usize::from(matches!(m, "write" | "writeln"));
            let Some(Tok::Str(template)) = args.get(first).and_then(|a| a.first()) else {
                continue;
            };
            for arg in placeholder_values(template, &args[first + 1..]) {
                if !is_safe(&arg) {
                    found.push(self.echo(k, template, &arg));
                }
            }
            seen.push((k, end));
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
            let into_a_message = self
                .push_str_receiver(k)
                .is_some_and(|r| self.sinks.read.contains(r));
            if !into_a_message {
                continue;
            }
            let arg = &self.code.t[k + 2..self.code.close(k + 1)];
            if !is_safe(arg) && !covers(formats, k) {
                found.push(self.echo(k, "<push_str>", arg));
            }
        }
    }

    /// In each sink: a concatenation (`+` outside any format macro), and an argument that is a value turned into text
    /// with no format macro.
    fn sink_echoes(&self, formats: &[Span], found: &mut Vec<Echo>) {
        for &(a, b) in &self.sinks.spans {
            let inner = &self.code.t[a + 1..b];
            if self.concatenates(formats, (a, b)) {
                found.push(self.echo(a, "<concatenation>", inner));
            }
            let values = split_args(inner).into_iter().filter_map(text_value);
            for value in values.filter(|v| self.is_raw_conversion(a, v)) {
                found.push(self.echo(a, "<expression>", value));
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
        is_bare_conversion(value) && !self.sinks.is_param_of_sink_helper(self.items, a, value)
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

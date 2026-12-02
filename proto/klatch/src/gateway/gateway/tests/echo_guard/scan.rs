//! The scan of one file: the format strings that reach an error text, a `push_str` into a message a sink reads, and
//! the arguments of a sink that concatenate or convert a value with no format string. The moved values (a field or a
//! parameter put into the text with no conversion) are in `moved_value`.

mod moved_value;

use super::cli_file::is_cli_file;
use super::exempt::{Exemption, let_init};
use super::items::{Items, Let};
use super::lex::Tok;
use super::log_fields::{is_log_macro, log_field_value, template_at};
use super::rules::{
    Echo, FORMAT_MACROS, NON_TEXT_FIELDS, SHOWN, always_a_sink, always_a_sink_in_cli, block_values,
    field_and_value, holds_only_format_args, is_bare_conversion, is_safe, placeholder_values,
};
use super::sinks::{Sinks, Span};
use super::tokens::{Code, split_args};
use moved_value::{is_field_path, unparenthesised};

/// The raw echoes in the source of one file.
pub(super) fn raw_echoes(file: &str, src: &str) -> Vec<Echo> {
    let code = Code::read(src);
    let items = Items::read(&code);
    let cli = is_cli_file(file);
    let sinks = Sinks::find(&code, &items, cli);
    let scan = Scan {
        file,
        code: &code,
        items: &items,
        sinks: &sinks,
        in_error_file: file.ends_with("domain/error.rs"),
        cli,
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
    /// The file is a command of the CLI, where the print macros are not sinks (#1900).
    cli: bool,
}

/// How many lets of a plain name (`let b = a; let c = b;`) are followed from a sink argument to a conversion.
const LET_HOPS: usize = 4;

/// Whether `k` is strictly inside one of the spans.
fn strictly_in(spans: &[Span], k: usize) -> bool {
    spans.iter().any(|&(a, b)| a < k && k < b)
}

/// The tokens without a leading `&`.
fn strip_ref(tokens: &[Tok]) -> &[Tok] {
    tokens.strip_prefix(&[Tok::P('&')]).unwrap_or(tokens)
}

/// Whether the added value of a mutation is a length or a count (`v.len()`, `it.count()`), which is a number.
fn is_counted(arg: &[Tok]) -> bool {
    let name = arg.len().checked_sub(3).and_then(|i| arg.get(i));
    arg.ends_with(&[Tok::P('('), Tok::P(')')])
        && matches!(name, Some(Tok::Id(m)) if m == "len" || m == "count")
}

/// Whether the added value of a mutation is safe, or a length or a count.
fn is_plain_value(arg: &[Tok]) -> bool {
    is_safe(arg) || is_counted(arg)
}

/// Where the statement that starts at `from` ends: its `;`, or the bracket that closes the group it is in.
fn statement_end(code: &Code, from: usize) -> usize {
    let mut depth = 0i32;
    let mut end = from;
    while end < code.len() {
        match &code.t[end] {
            Tok::P('(' | '[' | '{') => depth += 1,
            Tok::P(')' | ']' | '}') if depth == 0 => break,
            Tok::P(')' | ']' | '}') => depth -= 1,
            Tok::P(';') if depth == 0 => break,
            _ => {}
        }
        end += 1;
    }
    end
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
        let always = if self.cli {
            always_a_sink_in_cli(m)
        } else {
            always_a_sink(m)
        };
        self.in_error_file || always || self.in_sink_text(k)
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
            let args = split_args(self.code.inner(open, end));
            if !self.reaches_a_sink(m, k) && !self.writes_into_a_message(m, &args, k) {
                continue;
            }
            // write!(f, "..", args): the first piece is the writer; assert!(cond, "..", args): the condition
            let first = template_at(m, &args);
            found.extend(self.field_echoes(k, m, &args[..first.min(args.len())]));
            let Some(Tok::Str(template)) = args.get(first).and_then(|a| a.first()) else {
                continue;
            };
            found.extend(self.placeholder_echoes(k, template, &args[first + 1..]));
            if holds_only_format_args(m) {
                seen.push((k, end));
            }
        }
        seen
    }

    /// The structured fields of a log macro come before its message: `warn!(member = %m, "text")` (#1920).
    fn field_echoes(&self, k: usize, m: &str, fields: &[&[Tok]]) -> Vec<Echo> {
        if !is_log_macro(m) {
            return Vec::new();
        }
        let values = fields.iter().map(|field| log_field_value(field));
        values
            .filter(|value| !value.is_empty() && !is_safe(value))
            .map(|value| self.echo(k, "<field>", value))
            .collect()
    }

    /// The placeholders of the format string `template` of the macro at `k` whose value is not safe.
    fn placeholder_echoes(&self, k: usize, template: &str, args: &[&[Tok]]) -> Vec<Echo> {
        placeholder_values(template, args)
            .into_iter()
            .filter(|arg| !is_safe(arg))
            .map(|arg| self.echo(k, template, &arg))
            .collect()
    }

    /// Whether `write!(msg, ..)` or `writeln!(msg, ..)` at `k` writes into a plain-named message that a sink reads (#1918).
    fn writes_into_a_message(&self, m: &str, args: &[&[Tok]], k: usize) -> bool {
        let [Tok::Id(msg)] = args.first().copied().unwrap_or(&[]) else {
            return false;
        };
        matches!(m, "write" | "writeln") && self.is_message_a_sink_reads(msg, k)
    }

    /// Whether the plain name `msg`, used at `k`, is a message that a sink reads, by name or through other lets.
    fn is_message_a_sink_reads(&self, msg: &str, k: usize) -> bool {
        self.sinks.read.contains(msg) || self.sinks.reached_name(self.items, msg, k)
    }

    /// The receiver and the added value of a mutation of a message at `k`: `recv.push_str(..)`, `recv.extend(..)` and
    /// `recv += value;` (#1918).
    fn message_mutation_at(&self, k: usize) -> Option<(&str, &[Tok])> {
        let code = self.code;
        let call = matches!(code.id(k), Some("push_str" | "extend"))
            && code.p(k + 1, '(')
            && code.p(k - 1, '.');
        if call {
            let recv = code.id(k - 2)?;
            return Some((recv, code.inner(k + 1, code.close(k + 1))));
        }
        // `recv += value;`: the value runs to the `;` that ends the statement
        let compound = code.p(k, '+') && code.p(k + 1, '=') && !code.p(k + 2, '=');
        let recv = code.id(k.checked_sub(1)?).filter(|_| compound)?;
        Some((recv, &code.t[k + 2..statement_end(code, k + 2)]))
    }

    /// A value added to a message that a sink reads, outside any format macro: `push_str`, `extend` and `+=`.
    fn push_str_echoes(&self, formats: &[Span], found: &mut Vec<Echo>) {
        for k in 2..self.code.len() {
            let Some((recv, arg)) = self.message_mutation_at(k) else {
                continue;
            };
            if is_plain_value(arg) || covers(formats, k) {
                continue;
            }
            if self.is_message_a_sink_reads(recv, k) {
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
            let kinds = values.filter_map(|value| self.value_echo(a, value));
            found.extend(kinds.map(|(template, arg)| self.echo(a, template, arg)));
        }
    }

    /// The echo of one value of the sink opened at `a`, with the template that names its kind: a raw conversion, a
    /// moved value, or a conversion that a let before the sink made.
    fn value_echo<'s>(&'s self, a: usize, value: &'s [Tok]) -> Option<(&'static str, &'s [Tok])> {
        if self.is_raw_conversion(a, value) {
            return Some(("<expression>", value));
        }
        if self.is_moved_value(a, value) {
            return Some(("<moved>", value));
        }
        if !self.calls_a_free_helper(a) {
            return None;
        }
        leaves(value)
            .into_iter()
            .find_map(|v| self.let_conversion(a, v))
            .map(|init| ("<let>", init))
    }

    /// Whether the sink in `(a, b)` holds a `+` outside any format macro (and is not empty).
    fn concatenates(&self, formats: &[Span], (a, b): Span) -> bool {
        let plus = (a + 1..b).any(|k| self.code.t[k] == Tok::P('+') && !covers(formats, k));
        plus && a + 1 < b
    }

    fn exemption(&self) -> Exemption<'_> {
        Exemption {
            code: self.code,
            items: self.items,
            helpers: &self.sinks.error_names,
        }
    }

    /// Whether a sink argument (in the sink opened at `a`) converts a value to text, and the value is not a parameter
    /// of the sink helper it is in.
    fn is_raw_conversion(&self, a: usize, value: &[Tok]) -> bool {
        is_bare_conversion(value) && !self.exemption().holds(a, value)
    }

    /// Whether the sink opened at `a` is called as a function or constructor (`Err(..)`, `refuse(..)`, `Self::new(..)`,
    /// `self.refuse(..)`), not as a method of another value (`b.head(..)`): a method of that name may be another
    /// function of the same name, and its parameters are not read (#1910).
    fn calls_a_free_helper(&self, a: usize) -> bool {
        let code = self.code;
        let name = a.saturating_sub(1);
        !code.prev_p(name, '.') || code.id(name.saturating_sub(2)) == Some("self")
    }

    /// The conversion a sink argument that is a plain name was bound to by a let before the sink, in the same
    /// function: `let m = member.to_string(); Error::Invalid(m)`, also through other lets of a plain name. The nearest
    /// let of the name is read; a name that is bound again to a safe value is not an echo (#1910).
    fn let_conversion(&self, a: usize, value: &[Tok]) -> Option<&[Tok]> {
        let [Tok::Id(first)] = strip_ref(value) else {
            return None;
        };
        if first == "_" {
            return None;
        }
        let mut name = first.as_str();
        for _ in 0..LET_HOPS {
            let l = self.nearest_let(name, a)?;
            let init = strip_ref(let_init(self.code, l));
            if self.let_converts(a, l.start, init) {
                return Some(init);
            }
            let [Tok::Id(next)] = init else {
                return None;
            };
            name = next;
        }
        None
    }

    /// The nearest let of `name` before the sink at `a`, in the function that holds the sink.
    fn nearest_let(&self, name: &str, a: usize) -> Option<&Let> {
        let f = self.items.fn_start_at(a);
        self.items
            .lets
            .iter()
            .filter(|l| l.name == name && l.start < a && self.items.fn_start_at(l.start) == f)
            .max_by_key(|l| l.start)
    }

    /// Whether the initialiser of the let at `at` turns a value into text for the sink at `a`: a conversion, or a bare
    /// field path that the sink moves in as it is.
    fn let_converts(&self, a: usize, at: usize, init: &[Tok]) -> bool {
        let moved = is_field_path(init) && self.is_moving_sink(a);
        (is_bare_conversion(init) || moved) && !self.exemption().holds(at, init)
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

/// The values a sink argument may give: itself, or for `(v)`, a block, an `if` or a `match`, the values inside it,
/// to any depth (#1929).
fn leaves(value: &[Tok]) -> Vec<&[Tok]> {
    let value = strip_ref(value);
    if let Some(inner) = unparenthesised(value) {
        return leaves(inner);
    }
    let branches: Vec<&[Tok]> = block_values(value).collect();
    if branches.is_empty() {
        vec![value]
    } else {
        branches.into_iter().flat_map(leaves).collect()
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

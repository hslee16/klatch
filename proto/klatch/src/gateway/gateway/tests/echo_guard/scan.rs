//! The scan of one file: the format strings that reach an error text, a `push_str` into a message a sink reads, and
//! the arguments of a sink that concatenate or convert a value with no format string.

use super::cli_file::is_cli_file;
use super::exempt::{Exemption, in_arm_pattern, in_let_pattern, let_init, rebinds};
use super::items::{Func, Items, elements};
use super::lex::Tok;
use super::log_fields::{is_log_macro, log_field_value, template_at};
use super::rules::{
    Echo, FORMAT_MACROS, MOVING_SINKS, NON_TEXT_FIELDS, SHOWN, SINKS, always_a_sink,
    always_a_sink_in_cli, block_values, field_and_value, holds_only_format_args,
    is_bare_conversion, is_const_root, is_safe, placeholder_values,
};
use super::sinks::{Sinks, Span};
use super::tokens::{Code, close_of, split_args};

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
            // the structured fields of a log macro come before its message: `warn!(member = %m, "text")` (#1920)
            for field in args[..first.min(args.len())]
                .iter()
                .filter(|_| is_log_macro(m))
            {
                let value = log_field_value(field);
                if !value.is_empty() && !is_safe(value) {
                    found.push(self.echo(k, "<field>", value));
                }
            }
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

    /// Whether `write!(msg, ..)` or `writeln!(msg, ..)` at `k` writes into a plain-named message that a sink reads (#1918).
    fn writes_into_a_message(&self, m: &str, args: &[&[Tok]], k: usize) -> bool {
        let [Tok::Id(msg)] = args.first().copied().unwrap_or(&[]) else {
            return false;
        };
        matches!(m, "write" | "writeln")
            && (self.sinks.read.contains(msg.as_str())
                || self.sinks.reached_name(self.items, msg, k))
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
        let mut depth = 0i32;
        let mut end = k + 2;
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
        Some((recv, &code.t[k + 2..end]))
    }

    /// A value added to a message that a sink reads, outside any format macro: `push_str`, `extend` and `+=`.
    fn push_str_echoes(&self, formats: &[Span], found: &mut Vec<Echo>) {
        for k in 2..self.code.len() {
            let Some((recv, arg)) = self.message_mutation_at(k) else {
                continue;
            };
            let into_a_message =
                self.sinks.read.contains(recv) || self.sinks.reached_name(self.items, recv, k);
            let counted = arg.ends_with(&[Tok::P('('), Tok::P(')')])
                && matches!(arg.len().checked_sub(3).and_then(|i| arg.get(i)), Some(Tok::Id(m)) if m == "len" || m == "count");
            if into_a_message && !counted && !is_safe(arg) && !covers(formats, k) {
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
                } else if let Some(init) = self
                    .calls_a_free_helper(a)
                    .then(|| {
                        leaves(value)
                            .into_iter()
                            .find_map(|v| self.let_conversion(a, v))
                    })
                    .flatten()
                {
                    found.push(self.echo(a, "<let>", init));
                }
            }
        }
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
        let value = value.strip_prefix(&[Tok::P('&')]).unwrap_or(value);
        let [Tok::Id(first)] = value else {
            return None;
        };
        if first == "_" {
            return None;
        }
        let f = self.items.fn_start_at(a);
        let mut name = first.as_str();
        for _ in 0..LET_HOPS {
            let l = self
                .items
                .lets
                .iter()
                .filter(|l| l.name == name && l.start < a && self.items.fn_start_at(l.start) == f)
                .max_by_key(|l| l.start)?;
            let init = let_init(self.code, l);
            let init = init.strip_prefix(&[Tok::P('&')]).unwrap_or(init);
            let moved = is_field_path(init) && self.is_moving_sink(a);
            if (is_bare_conversion(init) || moved) && !self.exemption().holds(l.start, init) {
                return Some(init);
            }
            let [Tok::Id(next)] = init else {
                return None;
            };
            name = next;
        }
        None
    }

    /// Whether a sink argument (in the constructor opened at `a`) moves a value into the text
    /// with no conversion: a bare field path (`req.member`), or a bare `String` parameter of a public function, whose callers
    /// in other files are not read (#1870). A private helper's parameter is read at its callers instead.
    fn is_moving_sink(&self, a: usize) -> bool {
        self.code.prev_id(a).is_some_and(|s| {
            MOVING_SINKS.contains(&s)
                || (!SINKS.contains(&s) && self.sinks.error_names.iter().any(|n| n == s))
        })
    }

    fn is_moved_value(&self, a: usize, value: &[Tok]) -> bool {
        if !self.is_moving_sink(a) || is_safe(value) {
            return false;
        }
        // a parenthesised value moves what is inside: `Error::Invalid((m))` (#1929)
        if let Some(inner) = unparenthesised(value) {
            return self.is_moved_value(a, inner);
        }
        // a block, `if` or `match` argument moves what each of its branches gives (#1902)
        if block_values(value).any(|v| !is_const_root(v) && self.is_moved_value(a, v)) {
            return true;
        }
        // `req.member`, `req.pair.0`, and the value a `std::mem::take(&mut req.member)` moves out (#1918)
        let field_path = is_field_path(value) || is_field_path(taken(value));
        let [Tok::Id(name)] = value else {
            return field_path;
        };
        if self.is_moved_by_a_tuple_let(name, a) {
            return true;
        }
        self.items.fns.iter().any(|f| {
            f.public
                && f.start <= a
                && a <= f.end
                && ((f.owned.contains(name) && !rebinds(self.code, f.start, a, name))
                    || self.is_alias_of_a_parameter(f, name, a))
        })
    }

    /// Whether `name`, used at `a`, is bound by `let (x, name) = (v, w);` to the element that is a bare field path or a
    /// text parameter of the public function around it (#1918).
    fn is_moved_by_a_tuple_let(&self, name: &str, a: usize) -> bool {
        let code = self.code;
        let Some(f) = self.items.fn_at(a) else {
            return false;
        };
        (f.start + 1..a)
            .filter(|&j| code.id(j) == Some(name))
            .any(|j| {
                let mut depth = 0i32;
                let open = (0..j).rev().find(|&m| match &code.t[m] {
                    Tok::P(')') => {
                        depth += 1;
                        false
                    }
                    Tok::P('(') if depth == 0 => true,
                    Tok::P('(') => {
                        depth -= 1;
                        false
                    }
                    _ => false,
                });
                let Some(open) = open.filter(|&o| code.prev_id(o) == Some("let")) else {
                    return false;
                };
                let close = code.close(open);
                if !(code.p(close + 1, '=') && code.p(close + 2, '(')) {
                    return false;
                }
                let starts = elements(code, open);
                let pos = starts.iter().rposition(|&st| st <= j).unwrap_or(0);
                let init = close + 2;
                let init_starts = elements(code, init);
                let Some(&from) = init_starts.get(pos) else {
                    return false;
                };
                let to = init_starts.get(pos + 1).map_or(code.close(init), |n| n - 1);
                let value = code.t.get(from..to).unwrap_or(&[]);
                is_field_path(value)
                    || matches!(value, [Tok::Id(p)] if f.public
                        && f.owned.iter().any(|o| o == p)
                        && !rebinds(code, f.start, j, p))
            })
    }

    /// The tokens a pattern binding at `j` takes its value from: the initialiser of a `let` or `if let`, or the scrutinee
    /// of the `match` whose arm it is (#1918).
    fn pattern_source(&self, j: usize) -> Option<&[Tok]> {
        let code = self.code;
        if in_let_pattern(code, j) {
            let eq = (j + 1..code.len().min(j + 40))
                .find(|&m| code.p(m, '=') && !code.p(m + 1, '=') && !code.p(m + 1, '>'))?;
            let end = (eq + 1..code.len()).find(|&m| code.p(m, ';') || code.p(m, '{'))?;
            return code.t.get(eq + 1..end);
        }
        if in_arm_pattern(code, j) {
            let mut depth = 0i32;
            let open = (0..j).rev().find(|&m| match &code.t[m] {
                Tok::P('}') => {
                    depth += 1;
                    false
                }
                Tok::P('{') if depth == 0 => true,
                Tok::P('{') => {
                    depth -= 1;
                    false
                }
                _ => false,
            })?;
            let at = (open.saturating_sub(40)..open)
                .rev()
                .find(|&m| code.id(m) == Some("match"))?;
            return code.t.get(at + 1..open);
        }
        None
    }

    /// Whether `name`, used at `a` in `f`, is bound by a pattern from a parameter: `match member { m => .. }`,
    /// `if let Some(m) = Some(member)`, or a field of a struct pattern taken from a parameter (`let P { member, .. } = r`).
    fn is_alias_of_a_parameter(&self, f: &Func, name: &str, a: usize) -> bool {
        let code = self.code;
        let params = self.items.params_within(f.start, f.end);
        (f.start + 1..a)
            .filter(|&j| code.id(j) == Some(name))
            .any(|j| {
                let Some(source) = self.pattern_source(j) else {
                    return false;
                };
                let source = source.strip_prefix(&[Tok::P('&')]).unwrap_or(source);
                let plain = match source {
                    [Tok::Id(p)] => Some(p.as_str()),
                    [Tok::Id(w), Tok::P('('), Tok::Id(p), Tok::P(')')]
                        if w == "Some" || w == "Ok" =>
                    {
                        Some(p.as_str())
                    }
                    _ => None,
                };
                let in_struct_pattern = in_let_pattern(code, j)
                    && (0..j).rev().take(12).any(|m| code.p(m, '{'))
                    && !(0..j)
                        .rev()
                        .take(12)
                        .any(|m| code.id(m) == Some("let") && m + 1 == j);
                plain.is_some_and(|p| {
                    (f.owned.iter().any(|o| o == p) && !rebinds(code, f.start, j, p))
                        || (in_struct_pattern && params.iter().any(|q| q.as_str() == p))
                })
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

/// The tokens inside one pair of parentheses that wraps the whole value, `(m)` gives `m`; `(a).f()` and a call are not
/// one (a tuple `(a, b)` gives `a, b`, which is no value and so reads as nothing) (#1929).
fn unparenthesised(value: &[Tok]) -> Option<&[Tok]> {
    let inner = value
        .strip_prefix(&[Tok::P('(')])?
        .strip_suffix(&[Tok::P(')')])?;
    (close_of(value, 0) == value.len() - 1).then_some(inner)
}

/// The values a sink argument may give: itself, or for `(v)`, a block, an `if` or a `match`, the values inside it,
/// to any depth (#1929).
fn leaves(value: &[Tok]) -> Vec<&[Tok]> {
    let value = value.strip_prefix(&[Tok::P('&')]).unwrap_or(value);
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

/// Whether the tokens are a bare path of fields: `req.member`, `req.pair.0`.
fn is_field_path(value: &[Tok]) -> bool {
    value.len() > 2
        && value.iter().enumerate().all(|(k, t)| match t {
            Tok::Id(_) | Tok::Num => k % 2 == 0,
            Tok::P('.') => k % 2 == 1,
            _ => false,
        })
        && matches!(value.last(), Some(Tok::Id(_) | Tok::Num))
}

/// The place `std::mem::take(&mut place)` empties, or nothing for any other value.
fn taken(value: &[Tok]) -> &[Tok] {
    let at = value
        .iter()
        .position(|t| *t == Tok::Id("take".into()))
        .filter(|&k| {
            k >= 3
                && value[k - 2..k] == [Tok::P(':'), Tok::P(':')]
                && value[k - 3] == Tok::Id("mem".into())
        });
    let Some(k) = at else {
        return &[];
    };
    let inner = value
        .get(k + 2..value.len().saturating_sub(1))
        .unwrap_or(&[]);
    let inner = inner.strip_prefix(&[Tok::P('&')]).unwrap_or(inner);
    inner.strip_prefix(&[Tok::Id("mut".into())]).unwrap_or(&[])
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

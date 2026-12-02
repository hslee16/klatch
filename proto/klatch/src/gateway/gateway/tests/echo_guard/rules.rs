//! What counts as safe in an error text, what a format string reads, and the names that make an error text.

use super::lex::Tok;
use super::tokens::{close_of, split_args, text_of};

/// One raw echo found: where, the format string and the argument.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Echo {
    pub file: String,
    /// The function the echo is in: an allowlist entry holds for that site only.
    pub func: String,
    pub template: String,
    pub arg: String,
}

impl Echo {
    pub fn new(file: &str, func: String, template: &str, arg: &[Tok]) -> Echo {
        Echo {
            file: file.to_string(),
            func,
            template: template.to_string(),
            arg: text_of(arg),
        }
    }
}

/// The constructors and helpers that make an error text.
pub(super) const SINKS: &[&str] = &[
    "Invalid",
    "NotFound",
    "Backend",
    "Busy",
    "Bad",
    "fail_with",
    "rpc_error",
    "invalid",
    "refused",
    "reserved",
    "Other",
    "Err",
];

/// The constructors and structs that take their text as it is, so a bare value moved into one is an echo (#1870).
pub(super) const MOVING_SINKS: &[&str] = &[
    "Invalid", "NotFound", "Backend", "Busy", "Bad", "Other", "Refused", "Conflict",
];

/// The calls whose text is a panic message: a sink for the format inside, never a reason to exempt a helper (#1849).
pub(super) const PANIC_SINKS: &[&str] = &["expect"];

/// Names that hold a count, a time or a sequence number wherever they are formatted into an error.
const NUMBERS: &[&str] = &[
    "seq",
    "ttl",
    "secs",
    "secs_left",
    "held_secs",
    "limit",
    "count",
    "len",
    "age",
    "now",
];

/// The names that make a value shown: `shown`, `shown_path` (`shown` of a path, #1805) and `audit_target`.
pub(super) const SHOWN: &[&str] = &["shown", "shown_path", "audit_target"];

/// The macros that take a format string.
pub(super) const FORMAT_MACROS: &[&str] = &[
    "format",
    "format_args",
    "write",
    "writeln",
    "bail",
    "anyhow",
    "panic",
    "unreachable",
    "todo",
    "unimplemented",
    "assert",
    "assert_eq",
    "assert_ne",
    "debug_assert",
    "debug_assert_eq",
    "debug_assert_ne",
    "print",
    "println",
    "eprint",
    "eprintln",
    "trace",
    "debug",
    "info",
    "warn",
    "error",
];

/// The format macros whose text is an error or a panic message wherever they stand (#1849), and the macros that print
/// or log a message a person reads, where a raw caller name is as much an echo (#1900).
const ALWAYS_SINKS: &[&str] = &[
    "print",
    "println",
    "eprint",
    "eprintln",
    "trace",
    "debug",
    "info",
    "warn",
    "error",
    "bail",
    "anyhow",
    "panic",
    "unreachable",
    "todo",
    "unimplemented",
    "assert",
    "assert_eq",
    "assert_ne",
    "debug_assert",
    "debug_assert_eq",
    "debug_assert_ne",
];

/// The macros that print to the terminal of whoever runs the command.
const PRINTING: &[&str] = &["print", "println", "eprint", "eprintln"];

/// Whether the format macro `m` makes error text wherever it stands.
pub(super) fn always_a_sink(m: &str) -> bool {
    ALWAYS_SINKS.contains(&m)
}

/// The same inside a command of the CLI (`src/commands`), which prints its operator's own data and what other
/// members posted to the operator's terminal on purpose: the print macros are not sinks there, the log macros and the
/// panics still are (#1900, 131 prints of the tree were measured and all are in `commands`).
pub(super) fn always_a_sink_in_cli(m: &str) -> bool {
    always_a_sink(m) && !PRINTING.contains(&m)
}

/// Whether the file is a command of the CLI: under `src/commands` of this crate, by its full path. A checkout in a
/// directory named `commands` or `src`, a `commands` directory elsewhere in the crate, and another crate's
/// `src/commands` are no command.
pub(super) fn is_cli_file(file: &str) -> bool {
    file.starts_with(concat!(env!("CARGO_MANIFEST_DIR"), "/src/commands/"))
}

/// Whether every argument of the format macro `m` after its writer is a format argument the format pass reads.
pub(super) fn holds_only_format_args(m: &str) -> bool {
    matches!(m, "format" | "write" | "writeln" | "bail" | "anyhow")
}

/// Whether the format macro `m` makes an error value (not a panic message): `bail!` and `anyhow!`.
pub(super) fn makes_an_error(m: &str) -> bool {
    matches!(m, "bail" | "anyhow")
}

/// The index of the format string among the arguments of the format macro `m`: after the writer of `write!`, the
/// condition of `assert!` or the two sides of `assert_eq!`.
pub(super) fn template_index(m: &str) -> usize {
    match m {
        "write" | "writeln" | "assert" | "debug_assert" => 1,
        "assert_eq" | "assert_ne" | "debug_assert_eq" | "debug_assert_ne" => 2,
        _ => 0,
    }
}

/// The struct fields of a sink that are not text: the rule name is a literal of the code, the rest are numbers.
pub(super) const NON_TEXT_FIELDS: &[&str] = &["rule", "secs_left", "held_secs", "deadlock"];

/// The methods that turn a value into text (or keep it text) with no format string: the conversions, and the methods
/// of text, paths and lists that return text made of the value (`join`, `to_uppercase`, `trim`, ..., #1849).
pub(super) const CONVERSIONS: &[&str] = &[
    "to_string",
    "clone",
    "into",
    "to_owned",
    "to_vec",
    "join",
    "concat",
    "connect",
    "to_uppercase",
    "to_lowercase",
    "to_ascii_uppercase",
    "to_ascii_lowercase",
    "trim",
    "trim_start",
    "trim_end",
    "trim_matches",
    "trim_start_matches",
    "trim_end_matches",
    "strip_prefix",
    "strip_suffix",
    "replace",
    "replacen",
    "repeat",
    "as_str",
    "as_ref",
    "as_deref",
    "borrow",
    "to_str",
    "to_string_lossy",
    "into_owned",
    "into_string",
    "into_boxed_str",
    "display",
    "unwrap",
    "unwrap_or",
    "unwrap_or_default",
    "unwrap_or_else",
    "expect",
    "collect",
    "cloned",
    "escape_debug",
    "escape_default",
];

/// The types whose constructors turn their argument into text: `String::from(x)` (#1849).
pub(super) const TEXT_TYPES: &[&str] = &["String", "str", "Cow", "ToString", "ToOwned"];

/// The macros that make a literal: only a call `concat!(..)` is one, a local named `concat` is a value.
const LITERAL_MACROS: &[&str] = &["concat", "stringify"];

/// The roots of an expression that is not a value turned into text: a constructor, a format or a shown value.
const NOT_A_VALUE_ROOT: &[&str] = &["String", "format", "shown", "shown_path", "audit_target"];

/// Whether the expression is exactly one call of `shown` (or `shown_path` or `audit_target`): the identifier (alone or
/// as the last path segment) and then a parenthesis that closes at the very end. `xshown(..)` and `shown(a).b` are not.
pub(super) fn is_shown_call(e: &[Tok]) -> bool {
    let e = e.strip_prefix(&[Tok::P('&')]).unwrap_or(e);
    let Some(open) = e.iter().position(|x| *x == Tok::P('(')) else {
        return false;
    };
    open > 0
        && matches!(&e[open - 1], Tok::Id(f) if SHOWN.contains(&f.as_str()))
        && is_path_prefix(&e[..open - 1])
        && close_of(e, open) == e.len() - 1
}

/// Whether the tokens before `shown` are only path segments `a::b::`, read pairwise from the start (the last token is
/// not checked on its own, as it never was).
fn is_path_prefix(pre: &[Tok]) -> bool {
    let mut k = 0;
    while k + 1 < pre.len() {
        match (&pre[k], &pre[k + 1]) {
            (Tok::Id(_), Tok::P(':')) => k += 2,
            (Tok::P(':'), Tok::Id(_)) => k += 1,
            _ => return false,
        }
    }
    true
}

fn first_id(e: &[Tok]) -> Option<&str> {
    first_id_of(e.iter())
}

fn last_id(e: &[Tok]) -> Option<&str> {
    first_id_of(e.iter().rev())
}

fn first_id_of<'a>(mut it: impl Iterator<Item = &'a Tok>) -> Option<&'a str> {
    it.find_map(|x| match x {
        Tok::Id(s) => Some(s.as_str()),
        _ => None,
    })
}

fn is_const_name(s: &str) -> bool {
    s.chars()
        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

/// An expression that is not caller text: a number, a literal, a constant, or a chain whose root is a counter.
pub(super) fn is_plain(e: &[Tok]) -> bool {
    if matches!(e, [] | [Tok::Num | Tok::Str(_)]) {
        return true;
    }
    let path_only = e.iter().all(|x| matches!(x, Tok::Id(_) | Tok::P(':')));
    is_counter(e) || (path_only && last_id(e).is_some_and(is_const_name))
}

/// A chain whose root is a counter and that reads nothing else: `seq`, `count.max(1)`, `ttl.as_secs()`; not a field of
/// it (`count.member_name`, #1849) nor a value passed to it.
fn is_counter(e: &[Tok]) -> bool {
    let Some(r) = e.iter().position(|x| matches!(x, Tok::Id(_))) else {
        return false;
    };
    let reads_only_counters = |j: usize| match &e[j] {
        Tok::Id(s) => {
            e.get(j + 1) == Some(&Tok::P('(')) || NUMBERS.contains(&s.as_str()) || is_const_name(s)
        }
        Tok::Str(_) => false,
        _ => true,
    };
    first_id(e).is_some_and(|x| NUMBERS.contains(&x)) && (r + 1..e.len()).all(reads_only_counters)
}

/// Whether a value is shown or plain, so it may stand in an error text.
pub(super) fn is_safe(e: &[Tok]) -> bool {
    is_shown_call(e) || is_plain(e)
}

/// The identifiers a format string reads, in order of the arguments: `(inline name)` for `{name}` and `None` for a
/// positional `{}`, `{:?}` or `{0}`.
pub(super) fn placeholders(template: &str) -> Vec<Option<String>> {
    let c: Vec<char> = template.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < c.len() {
        if c[i] == '{' && c.get(i + 1) == Some(&'{') {
            i += 2;
        } else if c[i] == '{' {
            let j = (i + 1..c.len()).find(|&j| c[j] == '}').unwrap_or(c.len());
            out.push(placeholder_name(&c[i + 1..j]));
            i = j + 1;
        } else {
            i += 1;
        }
    }
    out
}

/// The name a placeholder body reads (`name` of `name:?`), or `None` for a positional one.
fn placeholder_name(body: &[char]) -> Option<String> {
    let body: String = body.iter().collect();
    let name = body.split(':').next().unwrap_or("").trim().to_string();
    (!name.is_empty() && !name.chars().all(|x| x.is_ascii_digit())).then_some(name)
}

/// Whether a format argument is named: `name = value` (and not `a == b`).
fn is_named_arg(a: &[Tok]) -> bool {
    a.len() > 1
        && matches!(&a[0], Tok::Id(_))
        && a[1] == Tok::P('=')
        && a.get(2) != Some(&Tok::P('='))
}

/// The value each placeholder of `template` reads, from the arguments after the format string.
pub(super) fn placeholder_values(template: &str, args: &[&[Tok]]) -> Vec<Vec<Tok>> {
    let positional: Vec<&[Tok]> = args.iter().filter(|a| !is_named_arg(a)).copied().collect();
    let named: Vec<(&str, &[Tok])> = args
        .iter()
        .filter(|a| is_named_arg(a))
        .filter_map(|a| match &a[0] {
            Tok::Id(n) => Some((n.as_str(), &a[2..])),
            _ => None,
        })
        .collect();
    let mut next = 0;
    let mut out = Vec::new();
    for ph in placeholders(template) {
        out.push(match ph {
            Some(name) => match named.iter().find(|(n, _)| *n == name) {
                Some((_, e)) => e.to_vec(),
                None => vec![Tok::Id(name)],
            },
            None => {
                next += 1;
                positional
                    .get(next - 1)
                    .map(|e| e.to_vec())
                    .unwrap_or_default()
            }
        });
    }
    out
}

/// A struct field `name: value` of a sink argument: the field name, if any, and the value.
pub(super) fn field_and_value(piece: &[Tok]) -> (Option<&str>, &[Tok]) {
    match (piece.first(), piece.get(1)) {
        (Some(Tok::Id(f)), Some(Tok::P(':'))) if piece.get(2) != Some(&Tok::P(':')) => {
            (Some(f.as_str()), &piece[2..])
        }
        _ => (None, piece),
    }
}

/// Whether a sink argument is a value turned into text with no format string: `x.to_string()`, `x.clone()`,
/// `x.into()`, `names.join(..)`, a conversion at the top level of the argument (not inside a call it contains), a
/// text constructor of a value (`String::from(x)`, also by a full path or `<String as From<&str>>::from(x)`), or a
/// block or an `if` or `match` whose value is one (#1873).
pub(super) fn is_bare_conversion(piece: &[Tok]) -> bool {
    let piece = piece.strip_prefix(&[Tok::P('&')]).unwrap_or(piece);
    if is_safe(piece) || piece.contains(&Tok::Id("format".into())) {
        return false;
    }
    (is_value_root(piece) && converts_at_top(piece, |m| m != "to_string" || is_name_root(piece)))
        || constructs_text(piece)
        || block_values(piece).any(|v| !is_const_root(v) && is_bare_conversion(v))
}

/// Whether the piece is rooted in a name, or in a parenthesised or array value that is not a deref (`(name)`,
/// `(r.member)`, `(name.trim())`, `[name][0]`), where `to_string` may be a number's display. A deref `(*n)` is left
/// out: without the type, `(*n).to_string()` is as likely a number as text.
fn is_name_root(piece: &[Tok]) -> bool {
    match piece.first() {
        Some(Tok::Id(_) | Tok::P('[')) => true,
        Some(Tok::P('(')) => piece.get(1) != Some(&Tok::P('*')),
        _ => false,
    }
}

/// Whether the piece starts with a constant method call that mixes in no caller value: `NAME.to_string()`, or a chain
/// of calls (`NAME.trim().repeat(2)`) whose every argument is safe. `TEMPLATE.replace("{}", name)` and
/// `SEP.join(names)` are not, and are read as a value (#1912).
fn is_const_root(piece: &[Tok]) -> bool {
    let root = matches!(piece.first(), Some(Tok::Id(r)) if is_const_name(r))
        && piece.get(1) == Some(&Tok::P('.'));
    root && calls_take_only_safe(piece)
}

/// Whether every argument of every call in the piece is safe: `NAME.trim().repeat(2)` is, `NAME.replace("{}", name)`
/// and `why.chars().chain(member.chars())` are not.
pub(super) fn calls_take_only_safe(piece: &[Tok]) -> bool {
    call_groups(piece).all(|group| split_args(group).iter().all(|a| is_safe(a)))
}

/// The argument lists of the calls of the piece: the tokens inside each `(..)` that follows a name.
fn call_groups(piece: &[Tok]) -> impl Iterator<Item = &[Tok]> {
    (1..piece.len())
        .filter(|&k| piece[k] == Tok::P('(') && names_a_call(piece, k - 1))
        .map(|k| piece.get(k + 1..close_of(piece, k)).unwrap_or(&[]))
}

/// Whether the token at `k`, before a `(`, ends the name of a call: an identifier, or the `>` that closes a turbofish
/// `name::<T>` (nested `<..>` included). (The `::` before the `<` is not needed to tell a turbofish from a comparison:
/// valid Rust has no `a < b > (c)`, so dropping that check changes no result and no case pins it.)
fn names_a_call(piece: &[Tok], k: usize) -> bool {
    match &piece[k] {
        Tok::Id(_) => true,
        Tok::P('>') => turbofish_start(piece, k).is_some_and(|lt| {
            lt >= 3
                && piece[lt - 1] == Tok::P(':')
                && piece[lt - 2] == Tok::P(':')
                && matches!(piece[lt - 3], Tok::Id(_))
        }),
        _ => false,
    }
}

/// The index of the `<` that the `>` at `gt` closes (an arrow `->` is no bracket).
fn turbofish_start(piece: &[Tok], gt: usize) -> Option<usize> {
    let mut depth = 0i32;
    for m in (0..=gt).rev() {
        match piece[m] {
            Tok::P('>') if m > 0 && piece[m - 1] == Tok::P('-') => {}
            Tok::P('>') => depth += 1,
            Tok::P('<') => {
                depth -= 1;
                if depth == 0 {
                    return Some(m);
                }
            }
            _ => {}
        }
    }
    None
}

/// Whether the piece starts with something that may hold a caller value: a name (not a constructor, a format, a shown
/// value or a literal macro `concat!`), a deref, a parenthesised plain path (`(*name)`, not `(a - b)` or `(f(x))`), or
/// an array that holds a name (`[name, "!"]`, not `["a", "b"]`).
fn is_value_root(piece: &[Tok]) -> bool {
    match piece.first() {
        Some(Tok::Id(r)) if LITERAL_MACROS.contains(&r.as_str()) => {
            piece.get(1) != Some(&Tok::P('!'))
        }
        Some(Tok::Id(r)) => !NOT_A_VALUE_ROOT.contains(&r.as_str()),
        Some(Tok::P('*')) => true,
        Some(Tok::P('(')) => {
            let inner = piece.get(1..close_of(piece, 0)).unwrap_or(&[]);
            let inner = inner.strip_prefix(&[Tok::P('*')]).unwrap_or(inner);
            is_path_chain(inner)
        }
        Some(Tok::P('[')) => piece
            .get(1..close_of(piece, 0))
            .unwrap_or(&[])
            .iter()
            .any(|t| matches!(t, Tok::Id(i) if !is_const_name(i))),
        _ => false,
    }
}

/// Whether the tokens are a path with method calls, `name`, `r.member`, `name.trim()`, `name.trim_matches('x')`: names
/// and dots, and an argument list only right after a method (not `f(x)` nor `a - b`).
fn is_path_chain(t: &[Tok]) -> bool {
    let mut k = 0;
    while k < t.len() {
        match &t[k] {
            Tok::Id(_) | Tok::P('.' | ':') => k += 1,
            Tok::P('(') if k > 0 && is_method_at(t, k - 1) => {
                k = close_of(t, k) + 1;
            }
            _ => return false,
        }
    }
    !t.is_empty()
}

/// Whether the identifier at `k` follows a `.`: a method, not a function.
fn is_method_at(t: &[Tok], k: usize) -> bool {
    matches!(t[k], Tok::Id(_)) && k > 0 && t[k - 1] == Tok::P('.')
}

/// The tokens after the last `;` of `body` that is at its own depth: a `;` inside a closure, a block, an array or the
/// arguments of a macro belongs to that inner group and does not end the block's statements (#1927). All of `body` when it
/// has none; nothing when it ends in one.
fn after_last_top_level_semicolon(body: &[Tok]) -> &[Tok] {
    let mut depth = 0i32;
    let mut start = 0;
    for (k, tok) in body.iter().enumerate() {
        match tok {
            Tok::P('(' | '[' | '{') => depth += 1,
            Tok::P(')' | ']' | '}') => depth -= 1,
            Tok::P(';') if depth == 0 => start = k + 1,
            _ => {}
        }
    }
    &body[start..]
}

/// The value expressions of a block-like piece: `{ a; b }` gives `b`, `if c { a } else { b }` gives `a` and `b`, and
/// `match x { p => a, q => b }` gives `a` and `b`. Nothing for any other piece.
pub(super) fn block_values(piece: &[Tok]) -> impl Iterator<Item = &[Tok]> {
    let is_match = piece.first() == Some(&Tok::Id("match".into()));
    let blocklike = matches!(piece.first(), Some(Tok::P('{')))
        || matches!(piece.first(), Some(Tok::Id(w)) if ["if", "match", "unsafe"].contains(&w.as_str()));
    let mut out: Vec<&[Tok]> = Vec::new();
    let mut depth = 0i32;
    let mut open = 0;
    for (k, tok) in piece.iter().enumerate().filter(|_| blocklike) {
        match tok {
            Tok::P('(' | '[') => depth += 1,
            Tok::P(')' | ']') => depth -= 1,
            Tok::P('{') => {
                if depth == 0 {
                    open = k;
                }
                depth += 1;
            }
            Tok::P('}') => {
                depth -= 1;
                if depth == 0 {
                    let body = &piece[open + 1..k];
                    if is_match {
                        out.extend(split_args(body).into_iter().filter_map(arm_value));
                    } else {
                        out.push(after_last_top_level_semicolon(body));
                    }
                }
            }
            _ => {}
        }
    }
    out.into_iter()
}

/// The value of a match arm `pattern => value`.
fn arm_value(arm: &[Tok]) -> Option<&[Tok]> {
    let at = arm
        .windows(2)
        .position(|w| w == [Tok::P('='), Tok::P('>')])?;
    Some(&arm[at + 2..])
}

/// Whether the piece is a call of a text constructor (`String::from(x)`, `Cow::from(x)`, `std::string::String::from(x)`,
/// `<String as From<&str>>::from(x)`) with an argument that is not safe.
fn constructs_text(piece: &[Tok]) -> bool {
    let Some(open) = piece.iter().position(|x| *x == Tok::P('(')) else {
        return false;
    };
    let is_text_type =
        |t: Option<&Tok>| matches!(t, Some(Tok::Id(r)) if TEXT_TYPES.contains(&r.as_str()));
    // `Type::fn(` : the type is four tokens before the parenthesis; a qualified `<Type as Tr>::fn(` starts with it
    let at = open.checked_sub(4).and_then(|j| piece.get(j));
    let typed = (is_text_type(at)
        && piece.get(open - 3..open - 1) == Some(&[Tok::P(':'), Tok::P(':')][..]))
        || (piece.first() == Some(&Tok::P('<')) && is_text_type(piece.get(1)))
        || is_text_type(piece.first());
    let args = piece.get(open + 1..close_of(piece, open)).unwrap_or(&[]);
    typed && split_args(args).iter().any(|a| !is_safe(a))
}

/// Whether a method of the top level of the piece is a conversion that `counts`.
fn converts_at_top(piece: &[Tok], counts: impl Fn(&str) -> bool) -> bool {
    let mut depth = 0i32;
    let mut converts = false;
    for (m, tok) in piece.iter().enumerate() {
        match tok {
            Tok::P('(' | '[' | '{') => depth += 1,
            Tok::P(')' | ']' | '}') => depth -= 1,
            Tok::P('.') if depth == 0 => converts |= is_method(piece, m + 1, &counts),
            _ => {}
        }
    }
    converts
}

/// Whether the identifier at `m` (after a `.`) is a conversion.
fn is_method(piece: &[Tok], m: usize, counts: &impl Fn(&str) -> bool) -> bool {
    matches!(piece.get(m), Some(Tok::Id(f)) if CONVERSIONS.contains(&f.as_str()) && counts(f))
}

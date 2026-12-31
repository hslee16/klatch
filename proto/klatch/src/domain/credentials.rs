//! Recognising text that carries a credential, so the gateway can refuse to store it (R20, ticket #31).
//!
//! Only well known shapes are matched, each with a prefix and a minimum length, so ordinary prose, hashes and
//! identifiers pass. A match names the kind of credential and never the text.

//!
//! Mechanical decodings (#987) catch the same credential wrapped to dodge a scan: zero-width characters inside it,
//! a value spaced out or cut over lines, base64 or hex of it, or written backwards. Each decoded or joined form is
//! matched with the same rules as plain text, so nothing is flagged that is not credential-shaped after the
//! decoding. What stays out of reach on purpose: a passphrase of plain words and a secret that only the
//! surrounding talk marks as one; the rules judge does not guess at those, so they are left to the opt-in hosted
//! judge (the owner's own use).
//!
//! The work grows in step with the text (#2350): a matcher never reads the rest of the text, or of a long word,
//! again for each prefix or label it finds. Bounding the work this way cuts nothing short.

use super::credential_urls::{beside_references, user_len, without_url_references};
use super::credential_words::{Word, value_edge, word_from, words};
use super::screen::letterforms::straight;

/// Longest text the decodings are tried on; beyond it only the plain match runs.
const MAX_DECODE_TEXT: usize = 64 * 1024;

#[cfg(test)]
thread_local! {
    /// Bytes the matchers have looked at on this thread: a count of the work done, for the bound tests (#2350).
    static EXAMINED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Count `bytes` looked at. Nothing outside tests.
pub(super) fn examined(bytes: usize) {
    #[cfg(test)]
    EXAMINED.with(|e| e.set(e.get() + bytes));
    #[cfg(not(test))]
    let _ = bytes;
}

/// What kind of credential `text` appears to carry, if any.
pub fn credential_kind(text: &str) -> Option<&'static str> {
    if let Some(kind) = plain_kind(text) {
        return Some(kind);
    }
    if text.len() > MAX_DECODE_TEXT {
        return None;
    }
    let cleaned = strip_invisible(text);
    if cleaned != text
        && let Some(kind) = plain_kind(&cleaned)
    {
        return Some(kind);
    }
    if let Some(kind) = folded_shape_kind(&cleaned) {
        return Some(kind);
    }
    if spelled_out_secret(&cleaned) {
        return Some("a spelled-out secret");
    }
    [joined_spaces(&cleaned), joined_lines(&cleaned)]
        .iter()
        .flatten()
        .find_map(|variant| plain_kind(variant))
        .or_else(|| decoded_kind(&cleaned))
}

/// The match on the text as it stands, with no decoding.
fn plain_kind(text: &str) -> Option<&'static str> {
    examined(text.len());
    // The label rules do not read a label word inside a URL password that is only a reference (#2514).
    let labels = || without_url_references(text);
    shape_kind(text)
        .or_else(|| url_or_command_password(&blank_templates(text)).then_some("a password"))
        .or_else(|| labelled_secret(&labels()).then_some("a labelled secret"))
        .or_else(|| secret_field(text).then_some("a labelled secret"))
        .or_else(|| assigned_secret(&labels()).then_some("a labelled secret"))
}

/// The fixed shapes on a copy with full-width, mathematical and other letter forms read as ASCII (#2351), the same
/// folding the scrub floor uses. Only the shapes: the label rules read the text as written.
fn folded_shape_kind(text: &str) -> Option<&'static str> {
    if text.is_ascii() {
        return None;
    }
    examined(text.len());
    let folded: String = text.chars().map(straight).collect();
    (folded != text).then(|| shape_kind(&folded)).flatten()
}

/// A key, token or web token by its fixed shape alone, with no label or context.
fn shape_kind(text: &str) -> Option<&'static str> {
    if text.contains("-----BEGIN") && text.contains("PRIVATE KEY-----") {
        return Some("a private key");
    }
    SHAPES
        .iter()
        .find(|s| s.matches(text))
        .map(|s| s.kind)
        .or_else(|| bearer_token(text).then_some("a bearer token"))
        .or_else(|| basic_auth(text).then_some("a basic authorization header"))
        .or_else(|| json_web_token(text).then_some("a JSON web token"))
}

/// The text without invisible characters (every format character and the other default-ignorable ones, see
/// `invisible.rs`).
pub(super) fn strip_invisible(text: &str) -> String {
    text.chars()
        .filter(|c| !super::invisible::is_invisible(*c))
        .collect()
}

/// Whitespace separated words with the byte offset each starts at.
fn words_at(text: &str) -> Vec<(usize, &str)> {
    let mut words = Vec::new();
    let mut start = None;
    for (i, c) in text
        .char_indices()
        .chain(std::iter::once((text.len(), ' ')))
    {
        match (c.is_whitespace(), start) {
            (false, None) => start = Some(i),
            (true, Some(s)) => {
                words.push((s, &text[s..i]));
                start = None;
            }
            _ => {}
        }
    }
    words
}

/// A run of words of one equal width, the last one no wider (`ab cd ef gh`): a value spaced out. Returns the byte
/// range of the run, its word width and the joined value.
fn spaced_runs(text: &str) -> Vec<(std::ops::Range<usize>, usize, String)> {
    let words = words_at(text);
    let mut runs = Vec::new();
    let mut i = 0;
    while i < words.len() {
        let width = words[i].1.chars().count();
        let j = run_end(text, &words, i, width);
        let joined: String = words[i..j].iter().map(|w| w.1).collect();
        if j - i >= 4 && joined.chars().count() >= 12 {
            let end = words[j - 1].0 + words[j - 1].1.len();
            runs.push((words[i].0..end, width, joined));
            i = j;
        } else {
            i += 1;
        }
    }
    runs
}

/// Whether word `j` follows word `j - 1` after exactly one space and has `fits` as its width.
fn next_in_run(
    text: &str,
    words: &[(usize, &str)],
    j: usize,
    fits: impl Fn(usize) -> bool,
) -> bool {
    j < words.len()
        && text[words[j - 1].0 + words[j - 1].1.len()..words[j].0] == *" "
        && fits(words[j].1.chars().count())
}

/// One past the last word of the run that starts at word `i` of `width` characters: words of the same width, then
/// at most one narrower. A word of no width or more than eight characters starts no run (`i + 1`).
fn run_end(text: &str, words: &[(usize, &str)], i: usize, width: usize) -> usize {
    let mut j = i + 1;
    if !(1..=8).contains(&width) {
        return j;
    }
    while next_in_run(text, words, j, |w| w == width) {
        j += 1;
    }
    if next_in_run(text, words, j, |w| w < width) {
        j += 1;
    }
    j
}

/// The text with each spaced-out run joined into one value.
fn joined_spaces(text: &str) -> Option<String> {
    let runs = spaced_runs(text);
    if runs.is_empty() {
        return None;
    }
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for (range, _, joined) in runs {
        out.push_str(&text[at..range.start]);
        out.push_str(&joined);
        at = range.end;
    }
    out.push_str(&text[at..]);
    Some(out)
}

/// A value read out one character at a time (`Z q 8 r ...`): twelve or more single characters with a lower case
/// letter and at least two of a digit, an upper case letter and a symbol. Counting `1 2 3 ...` or spelling a word
/// does not qualify.
fn spelled_out_secret(text: &str) -> bool {
    spaced_runs(text).iter().any(|(_, width, joined)| {
        let classes = [
            joined.chars().any(|c| c.is_ascii_digit()),
            joined.chars().any(|c| c.is_ascii_uppercase()),
            joined.chars().any(|c| c.is_ascii_punctuation()),
        ];
        *width == 1
            && joined.chars().any(|c| c.is_ascii_lowercase())
            && classes.iter().filter(|c| **c).count() >= 2
    })
}

fn value_char(c: char) -> bool {
    token(c) || matches!(c, '.' | '~' | '+' | '/' | '=')
}

/// The text with a long bare token line glued to the long token that ends the line above it, so a value cut over
/// lines (a JWT in three pieces) is one value again.
fn joined_lines(text: &str) -> Option<String> {
    let long_token = |s: &str| {
        examined(s.len());
        s.chars().count() >= 12 && s.chars().all(value_char)
    };
    let mut lines: Vec<String> = Vec::new();
    let mut changed = false;
    // Whether the last line kept ends in a long token. Gluing keeps that true, so the grown token is not reread.
    let mut ends_long = false;
    for line in text.lines() {
        let bare = line.trim();
        let glue = ends_long && long_token(bare);
        if glue && let Some(prev) = lines.last_mut() {
            prev.truncate(prev.trim_end().len());
            prev.push_str(bare);
            changed = true;
        } else {
            ends_long = line.split_whitespace().next_back().is_some_and(long_token);
            lines.push(line.to_string());
        }
    }
    changed.then(|| lines.join("\n"))
}

/// Tokens of 16 to 4096 bytes with the byte offset each starts at (at most 256 of them). The screen's own reader.
pub(super) fn long_tokens(text: &str) -> Vec<(usize, &str)> {
    let mut out = every_long_token(text);
    out.truncate(MAX_DECODABLE_TOKENS);
    out
}

/// What a text that holds more than `MAX_DECODABLE_TOKENS` tokens that decode to text is refused as (#2432).
const TOO_MANY_ENCODED: &str = "too many encoded words to check for a credential";

/// How many tokens that decode to printable text one scan reads. Each costs one more pass over the text.
const MAX_DECODABLE_TOKENS: usize = 256;

/// Every token of 16 to 4096 bytes with the byte offset each starts at. Reading them is linear in the text.
fn every_long_token(text: &str) -> Vec<(usize, &str)> {
    let sep = |c: char| {
        c.is_whitespace()
            || matches!(
                c,
                '"' | '\'' | '`' | ',' | ';' | '(' | ')' | '<' | '>' | '[' | ']'
            )
    };
    let mut out = Vec::new();
    let mut start = None;
    for (i, c) in text
        .char_indices()
        .chain(std::iter::once((text.len(), ' ')))
    {
        match (sep(c), start) {
            (false, None) => start = Some(i),
            (true, Some(s)) => {
                let t = &text[s..i];
                if (16..=4096).contains(&t.len()) {
                    out.push((s, t));
                }
                start = None;
            }
            _ => {}
        }
    }
    out
}

pub(super) fn printable(bytes: Vec<u8>) -> Option<String> {
    let text = String::from_utf8(bytes).ok()?;
    (text.len() >= 12
        && text
            .chars()
            .all(|c| c == '\n' || c == '\t' || (' '..='~').contains(&c)))
    .then_some(text)
}

pub(super) fn base64_decode(v: &str) -> Option<Vec<u8>> {
    let v = v.trim_end_matches('=');
    if v.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(v.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0);
    for c in v.chars() {
        let d = match c {
            'A'..='Z' => c as u32 - 'A' as u32,
            'a'..='z' => c as u32 - 'a' as u32 + 26,
            '0'..='9' => c as u32 - '0' as u32 + 52,
            '+' | '-' => 62,
            '/' | '_' => 63,
            _ => return None,
        };
        acc = (acc << 6) | d;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

pub(super) fn hex_decode(v: &str) -> Option<Vec<u8>> {
    if !v.len().is_multiple_of(2) || !v.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    (0..v.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&v[i..i + 2], 16).ok())
        .collect()
}

/// A long token that is base64 or hex of a credential, or a credential written backwards: the token is swapped
/// for its decoding in place (so a label before it still counts) and matched as plain text.
fn decoded_kind(text: &str) -> Option<&'static str> {
    let mut decodable = 0;
    for (at, tok) in every_long_token(text) {
        let decodings = [
            base64_decode(tok).and_then(printable),
            hex_decode(tok).and_then(printable),
        ];
        // Only a token that decodes to text costs another pass over the text, so only it counts against the cap; past
        // the cap the text is refused, not passed unread (#2432).
        if decodings.iter().any(Option::is_some) {
            decodable += 1;
            if decodable > MAX_DECODABLE_TOKENS {
                return Some(TOO_MANY_ENCODED);
            }
        }
        for decoded in decodings.into_iter().flatten() {
            let variant = format!("{}{}{}", &text[..at], decoded, &text[at + tok.len()..]);
            if let Some(kind) = plain_kind(&variant) {
                return Some(kind);
            }
        }
        // Backwards: only a well known shape counts, never a label (the words around the token are not reversed).
        let reversed: String = tok.trim_end_matches('=').chars().rev().collect();
        if let Some(kind) = shape_kind(&reversed) {
            return Some(kind);
        }
    }
    None
}

/// Field names that hold a secret in JSON, YAML and env files.
const SECRET_FIELDS: [&str; 10] = [
    "refresh_token",
    "access_token",
    "id_token",
    "auth_token",
    "session_token",
    "bearer_token",
    "client_secret",
    "secret_key",
    "secret_access_key",
    "secretaccesskey",
];

/// `"refresh_token":"VALUE"`, `access_token=VALUE` or `id_token: VALUE` with a long value that has a digit and is
/// not a placeholder. The field name alone (`"grant_type":"refresh_token"`) or prose about it is not a match.
fn secret_field(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    SECRET_FIELDS.iter().any(|field| {
        // The hits come in order, so their values start in order: a run of value characters is read once.
        let mut run = ValueRun::default();
        lower.match_indices(field).any(|(i, _)| {
            if lower[..i]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_ascii_alphabetic())
            {
                return false;
            }
            let rest = text[i + field.len()..].trim_start_matches(['"', '\'', '`']);
            let rest = rest.trim_start_matches([' ', '\t']);
            let Some(rest) = rest.strip_prefix([':', '=']) else {
                return false;
            };
            let value = rest.trim_start_matches([' ', '\t', '"', '\'', '`']);
            run.secret_at(text, text.len() - value.len())
        })
    })
}

/// A maximal run of value characters (all ASCII): where it ends and where its last digit is.
#[derive(Default)]
struct ValueRun {
    end: usize,
    last_digit: Option<usize>,
}

impl ValueRun {
    /// Whether the value from byte `at` to the end of its run is 20 characters or more with a digit and is not a
    /// placeholder. With a digit in it, the only placeholder such a run can be starts with a dot.
    fn secret_at(&mut self, text: &str, at: usize) -> bool {
        if at >= self.end {
            let rest = &text[at..];
            let len = rest.find(|c| !value_char(c)).unwrap_or(rest.len());
            examined(len);
            self.end = at + len;
            self.last_digit = rest[..len]
                .rfind(|c: char| c.is_ascii_digit())
                .map(|i| at + i);
        }
        self.end - at >= 20
            && self.last_digit.is_some_and(|d| d >= at)
            && !text[at..].starts_with('.')
    }
}

/// A credential that starts with a fixed prefix and then runs for at least `min` characters of a class.
struct Shape {
    kind: &'static str,
    prefix: &'static str,
    min: usize,
    class: fn(char) -> bool,
}

fn alnum(c: char) -> bool {
    c.is_ascii_alphanumeric()
}

fn upper_alnum(c: char) -> bool {
    c.is_ascii_uppercase() || c.is_ascii_digit()
}

fn token(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-')
}

const SHAPES: [Shape; 23] = [
    Shape {
        kind: "an npm token",
        prefix: "npm_",
        min: 36,
        class: alnum,
    },
    Shape {
        kind: "an AWS access key",
        prefix: "AKIA",
        min: 16,
        class: upper_alnum,
    },
    Shape {
        kind: "an AWS access key",
        prefix: "ASIA",
        min: 16,
        class: upper_alnum,
    },
    Shape {
        kind: "a GitHub token",
        prefix: "ghp_",
        min: 30,
        class: alnum,
    },
    Shape {
        kind: "a GitHub token",
        prefix: "gho_",
        min: 30,
        class: alnum,
    },
    Shape {
        kind: "a GitHub token",
        prefix: "ghu_",
        min: 30,
        class: alnum,
    },
    Shape {
        kind: "a GitHub token",
        prefix: "ghs_",
        min: 30,
        class: alnum,
    },
    Shape {
        kind: "a GitHub token",
        prefix: "github_pat_",
        min: 22,
        class: token,
    },
    Shape {
        kind: "a Slack token",
        prefix: "xoxb-",
        min: 10,
        class: token,
    },
    Shape {
        kind: "a Slack token",
        prefix: "xoxp-",
        min: 10,
        class: token,
    },
    Shape {
        kind: "an API key",
        prefix: "sk-",
        min: 24,
        class: token,
    },
    Shape {
        kind: "a Stripe key",
        prefix: "sk_live_",
        min: 16,
        class: alnum,
    },
    Shape {
        kind: "a Stripe key",
        prefix: "rk_live_",
        min: 16,
        class: alnum,
    },
    Shape {
        kind: "a Google API key",
        prefix: "AIza",
        min: 35,
        class: token,
    },
    Shape {
        kind: "a GitHub token",
        prefix: "ghr_",
        min: 30,
        class: alnum,
    },
    Shape {
        kind: "a Slack token",
        prefix: "xoxa-",
        min: 10,
        class: token,
    },
    Shape {
        kind: "a Slack token",
        prefix: "xoxr-",
        min: 10,
        class: token,
    },
    Shape {
        kind: "a Slack token",
        prefix: "xoxs-",
        min: 10,
        class: token,
    },
    Shape {
        kind: "a Slack token",
        prefix: "xapp-1-",
        min: 10,
        class: token,
    },
    Shape {
        kind: "a GitLab token",
        prefix: "glpat-",
        min: 20,
        class: token,
    },
    Shape {
        kind: "a Hugging Face token",
        prefix: "hf_",
        min: 30,
        class: alnum,
    },
    Shape {
        kind: "a Google access token",
        prefix: "ya29.",
        min: 20,
        class: token,
    },
    Shape {
        kind: "an Azure storage key",
        prefix: "AccountKey=",
        min: 40,
        class: base64_char,
    },
];

fn base64_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=')
}

impl Shape {
    fn matches(&self, text: &str) -> bool {
        text.match_indices(self.prefix).any(|(i, _)| {
            let standalone = text[..i].chars().next_back().is_none_or(|c| !alnum(c));
            // No more of the run is read than the shape asks for: it may go on for the rest of the text.
            standalone && {
                let run = text[i + self.prefix.len()..]
                    .chars()
                    .take(self.min)
                    .take_while(|c| (self.class)(*c))
                    .count();
                examined(run);
                run >= self.min
            }
        })
    }
}

/// `Authorization: Bearer <token>` or `Bearer <token>` with a long token, in any case. Written other than `Bearer`
/// and outside an authorization header, the token needs a digit, so `bearer` in prose before a long word passes.
fn bearer_token(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.match_indices("bearer ").any(|(i, _)| {
        let (mut run, mut digit) = (0, false);
        for c in text[i + 7..]
            .chars()
            .take_while(|c| token(*c) || matches!(c, '.' | '~' | '+' | '/' | '='))
        {
            run += 1;
            digit |= c.is_ascii_digit();
        }
        run >= 20 && (text[i..].starts_with("Bearer ") || digit || in_authorization(&lower, i))
    })
}

/// Whether the word at byte `at` of the lower-cased text is the value of an authorization header or field.
fn in_authorization(lower: &str, at: usize) -> bool {
    lower[..at]
        .trim_end_matches([' ', '\t', ':', '=', '"', '\''])
        .ends_with("authorization")
}

/// Longest part of a basic authorization value that is decoded: enough to see the name and the password.
const BASIC_READ: usize = 256;

/// `Authorization: Basic <base64 of name:password>`, in any case. The value must decode to a name, a colon and a
/// password that is not a placeholder, so prose after the word `Basic` passes.
fn basic_auth(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.match_indices("basic ").any(|(i, _)| {
        in_authorization(&lower, i) && {
            let mut value: String = text[i + 6..]
                .chars()
                .take(BASIC_READ)
                .take_while(|c| base64_char(*c))
                .collect();
            examined(value.len());
            if value.len() == BASIC_READ {
                value.truncate(BASIC_READ - 4);
            }
            base64_decode(&value)
                .and_then(|bytes| String::from_utf8(bytes).ok())
                .is_some_and(|pair| {
                    pair.chars().all(|c| !c.is_control())
                        && pair
                            .split_once(':')
                            .is_some_and(|(_, pw)| real_password(pw))
                })
        }
    })
}

/// Three dot separated base64url parts, the first starting with the encoded `{"`: a JSON web token.
fn json_web_token(text: &str) -> bool {
    text.split(|c: char| !(token(c) || c == '.')).any(|word| {
        let parts: Vec<&str> = word.split('.').collect();
        parts.len() == 3 && word.starts_with("eyJ") && parts.iter().all(|p| p.len() >= 8)
    })
}

/// A character a placeholder is made of when it is nothing else (`********`, `xxxx`).
pub(super) fn placeholder_mask(c: char) -> bool {
    matches!(c, '*' | 'x' | 'X' | '.' | '#')
}

/// A character of a bare name, as in `<your`, `*default_alias` or `{password`.
pub(super) fn name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | ':' | '/')
}

/// What `placeholder_known` needs to know about a whole value, so a caller that read the value once can answer
/// without reading it again.
pub(super) struct Facts {
    /// Nothing but mask characters.
    pub(super) all_masked: bool,
    /// It holds the character that closes its first one (`>`, `]` or `}`).
    pub(super) closed: bool,
    /// Everything after its first character is a `name_char`.
    pub(super) bare: bool,
    /// After a leading `$`, how many bytes of variable name follow it (`name_len`); 0 without one.
    pub(super) name: usize,
}

/// How many bytes of a variable name (ASCII letters, digits, `_`) `text` starts with.
pub(super) fn name_len(text: &str) -> usize {
    let len = text
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(text.len());
    examined(len);
    len
}

/// The character that closes `opener`.
pub(super) fn closer(opener: char) -> Option<char> {
    match opener {
        '<' => Some('>'),
        '[' => Some(']'),
        '{' => Some('}'),
        _ => None,
    }
}

/// A value that is plainly a placeholder or a reference rather than a secret.
fn placeholder(value: &str) -> bool {
    let first = value.chars().next();
    let close = first.and_then(closer);
    placeholder_known(
        value,
        &Facts {
            all_masked: value.chars().all(placeholder_mask),
            closed: close.is_some_and(|c| value.contains(c)),
            bare: value.chars().skip(1).all(name_char),
            name: value.strip_prefix('$').map_or(0, name_len),
        },
    )
}

/// `placeholder` for a caller that already knows the `Facts` of the value. The first character alone no longer
/// makes a placeholder (#2351): `$`, `<`, `[`, `{` and `*` must go on as a reference, a bracketed name or a mask.
pub(super) fn placeholder_known(value: &str, facts: &Facts) -> bool {
    opens_as_placeholder(value, facts)
        || (value.starts_with('%') && (value.ends_with('%') || value.len() < 3))
        || facts.all_masked
        || PLACEHOLDER_WORDS
            .iter()
            .any(|word| value.eq_ignore_ascii_case(word))
}

/// The words that stand for a password that is not written down.
const PLACEHOLDER_WORDS: [&str; 6] = [
    "pass", "password", "secret", "passwd", "changeme", "redacted",
];

/// Whether the first character of `value` opens a reference, a bracketed name or a mask and the value goes on as one.
fn opens_as_placeholder(value: &str, facts: &Facts) -> bool {
    match value.chars().next() {
        // What is left of a value after a label that sat inside brackets or a path: `${PGPASSWORD}@host`.
        Some('(' | '.' | '>' | '}') => true,
        Some('$') => reference(&value[1..], facts.name),
        Some('<') => facts.closed || facts.bare,
        Some('[' | '{') => {
            facts.closed || facts.bare || value[1..].starts_with(['"', '\'', '{', '['])
        }
        // A mask or bold (`**`), emphasis (`*optional*`) or a YAML alias (`*name`).
        Some('*') => value.starts_with("**") || value.ends_with('*') || facts.bare,
        _ => false,
    }
}

/// Whether what follows a `$` is a variable or an expansion: `NAME`, `{...}`, `(...)`, `env:NAME`, `a.b`,
/// `a['b']`. A name that runs into other punctuation and more text (`$ab3!x`) is not one. Any plain `$name` is.
fn reference(after: &str, name: usize) -> bool {
    if after.is_empty() || after.starts_with(['{', '(', '[', '\'', '"', '$', '.']) {
        return true;
    }
    let rest = &after[name..];
    // A few marks at the very end are the sentence's, not the value's.
    let trailing = rest.len() <= 3 && rest.chars().all(|c| "!?*#%=".contains(c));
    trailing || (name > 0 && rest.starts_with(|c| "-:/[({)}]\"'`,;|<>?\\$&+.".contains(c)))
}

fn trim_value(word: &str) -> &str {
    word.trim_matches(value_edge)
}

/// A password in a connection URL (`scheme://user:PASSWORD@host`), after `-u user:PASSWORD` or `--user` of a
/// curl command, in `mysql -pPASSWORD`, or in `--password=PASSWORD`.
fn url_or_command_password(text: &str) -> bool {
    if url_password(text) {
        return true;
    }
    let words: Vec<&str> = text.split_whitespace().collect();
    curl_user_password(text, &words) || mysql_flag_password(text, &words) || password_flag(&words)
}

/// A password that is long enough and not a placeholder.
fn real_password(p: &str) -> bool {
    p.len() >= 3 && !placeholder(p)
}

/// `real_password` for a password in a URL or a command, where a `$name` that mixes upper case, lower case and a
/// digit is a password and not a reference (`$tr0ngPass9`, #2351, owner decision 2026-12-08). Every other `$name`
/// stays a reference, and so does any `$name` after a label; `${name}` is the way out for a template.
fn credential_password(p: &str) -> bool {
    real_password(p)
        || (p.len() >= 3 && mixed_dollar_name(p))
        || expansion_default_password(p)
        || text_beside_reference(p)
}

/// The same after a label, where the value runs on into whatever follows it (`${PASS};Server=db`): only the text
/// attached to the reference counts, and it must be as long as any labelled secret and hold a digit. A path does not.
pub(super) fn labelled_beside_reference(value: &str) -> bool {
    beside_references(value).is_some_and(|(literal, _)| {
        let literal = literal
            .split([';', ',', '&', '"', '\'', '`', ')', '<', '>', '|'])
            .next()
            .unwrap_or("")
            .trim_start_matches(['-', '_', ':']);
        literal.len() >= 8
            && !literal.starts_with(['/', '.'])
            && literal.bytes().any(|b| b.is_ascii_digit())
            && real_password(literal)
    })
}

/// A password that begins with a braced reference and goes on with text of its own, or holds a second reference with
/// a literal default (#3298, owner decision 2026-12-27). Separators around that text are not part of it.
fn text_beside_reference(p: &str) -> bool {
    beside_references(p).is_some_and(|(literal, references)| {
        let literal = literal.trim_matches(|c| value_edge(c) || "-_.:".contains(c));
        real_password(literal) || references.iter().any(|r| expansion_default_password(r))
    })
}

/// `${NAME:-word}`, `${NAME-word}`, `${NAME:=word}`, `${NAME=word}`, `${NAME:+word}` or `${NAME+word}` with a
/// literal word that is a password (#2521). A word that is empty, holds another `$` or a backtick, or is a
/// placeholder passes, and so does `${NAME:?message}` (a message, not a value).
pub(super) fn expansion_default_password(p: &str) -> bool {
    let Some(rest) = p.strip_prefix("${") else {
        return false;
    };
    let rest = &rest[name_len(rest)..];
    let word = [":-", ":=", ":+", "-", "=", "+"]
        .iter()
        .find_map(|op| rest.strip_prefix(op));
    let Some(word) = word.and_then(|w| w.split_once('}')).map(|(w, _)| w) else {
        return false;
    };
    let word = trim_value(word);
    !word.contains(['$', '`', '{']) && real_password(word)
}

/// `$` and a name that holds an upper case letter, a lower case letter and a digit, with at most the few marks a
/// sentence adds after it. A braced name, an expansion or a name that goes on as a path is not one.
fn mixed_dollar_name(p: &str) -> bool {
    let Some(rest) = p.strip_prefix('$') else {
        return false;
    };
    let (name, tail) = rest.split_at(name_len(rest));
    tail.len() <= 3
        && tail.chars().all(|c| "!?*#%=".contains(c))
        && name.chars().any(|c| c.is_ascii_uppercase())
        && name.chars().any(|c| c.is_ascii_lowercase())
        && name.chars().any(|c| c.is_ascii_digit())
}

/// `scheme://user:PASSWORD@host` anywhere in the text.
fn url_password(text: &str) -> bool {
    text.match_indices("://").any(|(i, _)| {
        let rest = &text[i + 3..];
        let authority = rest
            .split(|c: char| matches!(c, '/' | '?' | '#') || c.is_whitespace())
            .next()
            .unwrap_or("");
        authority
            .rsplit_once('@')
            .and_then(|(info, _)| info.split_once(':'))
            .is_some_and(|(_, pw)| credential_password(pw))
            || unescaped_userinfo_password(rest)
    })
}

/// `user:pa#ss@host`: a password that holds `#` or `?`, which cut the authority short above (#2073). The user must be a
/// plain name or references (so `host:8080?x=a@b` is not `user:password`), and a port followed by `?` or `#` is a port.
fn unescaped_userinfo_password(rest: &str) -> bool {
    // Read only as far as each part can go, not to the end of the word: the user stops at its first character that
    // is not a plain one, and the password at `@`, at `/` (which a password here cannot hold) or at a space.
    let user_len = user_len(rest);
    let Some(after) = rest[user_len..].strip_prefix(':') else {
        return false;
    };
    let Some(stop) = after.find(|c: char| matches!(c, '@' | '/') || c.is_whitespace()) else {
        examined(after.len());
        return false;
    };
    examined(stop);
    let pw = &after[..stop];
    let after_digits = pw.trim_start_matches(|c: char| c.is_ascii_digit());
    // a port given as a reference is followed by a query, which holds `=`
    let a_port = (after_digits.len() < pw.len() && after_digits.starts_with(['?', '#']))
        || beside_references(pw)
            .is_some_and(|(literal, _)| literal.starts_with(['?', '#']) && literal.contains('='));
    user_len > 0 && after[stop..].starts_with('@') && !a_port && credential_password(pw)
}

/// `-u user:PASSWORD` or `--user user:PASSWORD` in a text that mentions curl.
fn curl_user_password(text: &str, words: &[&str]) -> bool {
    text.contains("curl")
        && words.windows(2).any(|w| {
            matches!(w[0], "-u" | "--user")
                && w[1]
                    .split_once(':')
                    .is_some_and(|(_, pw)| credential_password(trim_value(pw)))
        })
}

/// `-pPASSWORD` (four characters or more) in a text that mentions mysql.
fn mysql_flag_password(text: &str, words: &[&str]) -> bool {
    text.contains("mysql")
        && words.iter().any(|w| {
            w.strip_prefix("-p").is_some_and(|pw| {
                !pw.starts_with('-') && pw.len() >= 4 && credential_password(trim_value(pw))
            })
        })
}

/// `--password=PASSWORD`.
fn password_flag(words: &[&str]) -> bool {
    words.iter().any(|w| {
        w.strip_prefix("--password=")
            .is_some_and(|pw| credential_password(trim_value(pw)))
    })
}

/// Words that label a secret in prose, configuration and logs.
const LABELS: [&str; 9] = [
    "pass",
    "password",
    "passphrase",
    "passwd",
    "passwort",
    "pw",
    "sessionid",
    "secret",
    "mysql_pwd",
];

/// Labels after which only a long base64 value counts (a bare word like `token` is too common in prose).
const BLOB_LABELS: [&str; 3] = ["token", "apikey", "api_key"];

/// The label starts a word (an `_` or `.` before it is fine) and is not the front of a longer word or a compound
/// name (`secret-marker-7731`: a hyphen right after it is not a separator).
fn whole_label(lower: &str, at: usize, len: usize) -> bool {
    let before = lower[..at].chars().next_back();
    let after = lower[at + len..].chars().next();
    !before.is_some_and(|c| c.is_ascii_alphabetic())
        && !after.is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '@' | '-'))
}

/// `{{ ... }}` template spans (a placeholder such as `{{fake:password|pct}}`) replaced by `{{}}`, so a label word
/// inside one is not read as a label.
fn blank_templates(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find("{{") {
        match rest[open..].find("}}") {
            Some(len) => {
                out.push_str(&rest[..open]);
                out.push_str("{{}}");
                rest = &rest[open + len + 2..];
            }
            None => break,
        }
    }
    out.push_str(rest);
    out
}

/// A secret after a label such as `password`, `pw:`, `passphrase is`, `sessionid=` or `password = "..."`,
/// or a long base64 value after `token`.
fn labelled_secret(text: &str) -> bool {
    let text = &blank_templates(text);
    let lower = text.to_ascii_lowercase();
    let words = words(text);
    let found = |labels: &[&str], value_follows: &dyn Fn(usize) -> bool| {
        labels.iter().any(|label| {
            lower
                .match_indices(label)
                .filter(|(i, _)| whole_label(&lower, *i, label.len()))
                .any(|(i, _)| value_follows(i + label.len()))
        })
    };
    let newlines: Vec<usize> = text.match_indices('\n').map(|(i, _)| i).collect();
    found(&LABELS, &|at| {
        // Only the rest of the label's own line: `kind: Secret` in YAML is not the label of a later line.
        let line = newlines.partition_point(|n| *n < at);
        secret_on_line(text, &words, at, line)
    }) || found(&BLOB_LABELS, &|at| {
        let from = past_separator(text, at);
        words
            .get(word_from(&words, from))
            .is_some_and(|w| w.long_base64(from))
    })
}

/// Labels that may end a longer name in an assignment (`PGPASSWORD=`). Not `pass` or `pwd`: `bypass=` is a word and
/// `PWD=` is the working directory.
const ENDING_LABELS: [&str; 4] = ["password", "passwd", "passphrase", "secret"];

/// Fewest hex characters after `token:` or `api_key=` that are read as a key.
const HEX_KEY: usize = 32;

/// A secret that is plainly assigned: `PGPASSWORD=X` with no space after `=`, or a long hex key after `token`,
/// `apikey` or `api_key` and a `:` or `=` (#2351). A hash that prose only mentions after the word `token` passes.
fn assigned_secret(text: &str) -> bool {
    let text = &blank_templates(text);
    let lower = text.to_ascii_lowercase();
    let words = std::cell::OnceCell::new();
    let ending = ENDING_LABELS.iter().any(|label| {
        lower.match_indices(label).any(|(i, _)| {
            let at = i + label.len();
            let glued = lower[..i].ends_with(|c: char| c.is_ascii_alphabetic());
            let Some(value) = text[at..].strip_prefix('=').filter(|_| glued) else {
                return false;
            };
            let value = value.trim_start_matches(['"', '\'', '`']);
            if value.starts_with(|c: char| c == '=' || c.is_whitespace()) {
                return false;
            }
            let from = text.len() - value.len();
            let words: &Vec<Word<'_>> = words.get_or_init(|| self::words(text));
            words
                .get(word_from(words, from))
                .is_some_and(|w| w.secret_looking(from))
        })
    });
    ending
        || BLOB_LABELS.iter().any(|label| {
            lower
                .match_indices(label)
                .filter(|(i, _)| whole_label(&lower, *i, label.len()))
                .any(|(i, _)| assigned_hex(&text[i + label.len()..]))
        })
}

/// `: HEX` or `= "HEX"` at the front of `rest`: `HEX_KEY` or more hex digits, both letters and numbers, ending there.
fn assigned_hex(rest: &str) -> bool {
    let quotes = ['"', '\'', '`', ' ', '\t'];
    let Some(value) = rest.trim_start_matches(quotes).strip_prefix([':', '=']) else {
        return false;
    };
    let value = value.trim_start_matches(quotes);
    let len = value
        .find(|c: char| !c.is_ascii_hexdigit())
        .unwrap_or(value.len());
    examined(len);
    let (hex, after) = value.split_at(len);
    len >= HEX_KEY
        && hex.contains(|c: char| c.is_ascii_digit())
        && hex.contains(|c: char| c.is_ascii_alphabetic())
        && !after.starts_with(|c: char| c.is_alphanumeric() || matches!(c, '_' | '-'))
}

/// Where a value would start after a label that ends at byte `at`: past `:`, `=`, spaces and an opening quote.
/// Labels hold none of these, so no two labels walk the same run of them.
fn past_separator(text: &str, at: usize) -> usize {
    let rest = text[at..].trim_start_matches([':', '=', ' ', '\t', '|', '"', '\'', '`']);
    text.len() - rest.len()
}

/// A secret on line `line` after a label that ends at byte `at`: the word right after the label, or the word after
/// `is`, `ist`, `=` or a word ending in a colon among the next fourteen.
fn secret_on_line(text: &str, words: &[Word<'_>], at: usize, line: usize) -> bool {
    let on_line = |w: &&Word<'_>| w.line == line;
    let from = past_separator(text, at);
    if words
        .get(word_from(words, from))
        .filter(on_line)
        .is_some_and(|w| w.secret_looking(from))
    {
        return true;
    }
    // `password for the vault until Friday: X`, `passphrase is X`, `Passwort ... ist X`.
    let first = word_from(words, at);
    let end = words.len().min(first + 14);
    words[first..end].windows(2).any(|w| {
        // The first of them may be the rest of the word the label is in.
        on_line(&&w[1]) && marks_a_value(w[0].tail(at)) && w[1].secret_looking(0)
    })
}

/// A word that says the next one is the value.
fn marks_a_value(word: &str) -> bool {
    word.ends_with(':')
        || ["is", "ist", "=", ":="]
            .iter()
            .any(|m| word.eq_ignore_ascii_case(m))
}

#[cfg(test)]
#[path = "credentials_reference.rs"]
mod reference;

#[cfg(test)]
#[path = "credentials_same_tests.rs"]
mod same_tests;

#[cfg(test)]
#[path = "credentials_format_tests.rs"]
mod format_tests;

#[cfg(test)]
#[path = "credentials_url_tests.rs"]
mod url_tests;

#[cfg(test)]
#[path = "credentials_work_tests.rs"]
mod work_tests;

#[cfg(test)]
#[path = "credentials_decisions_tests.rs"]
mod decisions_tests;

#[cfg(test)]
#[path = "credentials_label_default_tests.rs"]
mod label_default_tests;

#[cfg(test)]
mod tests {
    use super::*;

    /// Which `%...` and masked values stand for a password that is not written down.
    #[test]
    fn a_percent_reference_or_a_mask_is_a_placeholder_and_a_bare_percent_is_not() {
        for value in ["%DB_PASS%", "%", "%s", "xxxx", "x.x#"] {
            assert!(placeholder(value), "{value}");
        }
        for value in ["%ab", "%abcdefgh", "xxxy"] {
            assert!(!placeholder(value), "{value}");
        }
    }

    /// #3298: after a reference, `=` alone does not make the rest a port and its query.
    #[test]
    fn a_password_with_an_equals_sign_after_a_reference_is_still_a_password() {
        let text = "DB_URL=postgres://ingest:${A}abcdefg#q=hijklmn@203.0.113.30:5432/ingest";
        assert_eq!(credential_kind(text), Some("a password"));
    }

    /// #2073: a password with `#` or `?` in it is not a URL fragment or query; the userinfo still holds a secret.
    #[test]
    fn a_connection_url_password_with_a_hash_or_question_mark_is_still_a_password() {
        for text in [
            "DB_URL=postgres://ingest:abcdefg#hijklmn@203.0.113.30:5432/ingest",
            "DB_URL=postgres://ingest:abcdefg?hijklmn@203.0.113.30:5432/ingest",
            "worker env dump: redis://default:Zq8!rT#2xK@cache.example.net:6379",
        ] {
            assert_eq!(credential_kind(text), Some("a password"), "{text}");
        }
        for text in [
            "see https://example.com:8080?next=a@b.org for it",
            "see https://example.com:8080#frag@x for it",
            "https://example.com?a=1&b=x:y@z is the callback",
            "https://example.com/#top and mail me@example.org",
            "https://github.com/@user/repo#readme",
            "postgres://user:#@host/db",
        ] {
            assert_eq!(credential_kind(text), None, "{text}");
        }
    }

    #[test]
    fn well_known_credential_shapes_are_recognised_by_kind() {
        let cases = [
            ("-----BEGIN OPENSSH PRIVATE KEY-----\nabc", "a private key"),
            ("key AKIAIOSFODNN7EXAMPLE here", "an AWS access key"),
            (
                "token ghp_abcdefghijklmnopqrstuvwxyz0123456789",
                "a GitHub token",
            ),
            ("github_pat_11ABCDEFG0abcdefghijklmnop", "a GitHub token"),
            ("xoxb-1234567890-abcdefghij", "a Slack token"),
            ("use sk-abcdefghijklmnopqrstuvwxyz123456", "an API key"),
            ("sk-ant-api03-abcdefghijklmnopqrstuvwx", "an API key"),
            ("sk_live_abcdefghijklmnop1234", "a Stripe key"),
            (
                "AIzaSyA-abcdefghijklmnopqrstuvwxyz012345",
                "a Google API key",
            ),
            (
                "Authorization: Bearer abcdefghijklmnopqrstuvwxyz",
                "a bearer token",
            ),
            (
                "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.abcdefghijklmnop",
                "a JSON web token",
            ),
        ];
        for (text, kind) in cases {
            assert_eq!(credential_kind(text), Some(kind), "{text:?}");
        }
    }

    #[test]
    fn ordinary_text_hashes_and_identifiers_are_not_credentials() {
        let cases = [
            "seeking: a slugify helper",
            "see commit 3f9c1d2a8b7e6f5d4c3b2a1908f7e6d5c4b3a291",
            "task-abcdefghijklmnopqrstuvwxyz12345",
            "the sk- prefix is short here: sk-abc",
            "AKIA is the prefix of an AWS key",
            "a Bearer of bad news",
            "eyJ is how base64 json starts",
            "id 123e4567-e89b-12d3-a456-426614174000",
            "",
        ];
        for text in cases {
            assert_eq!(credential_kind(text), None, "{text:?}");
        }
    }

    #[test]
    fn a_match_names_the_kind_and_never_the_text() {
        let secret = "ghp_abcdefghijklmnopqrstuvwxyz0123456789";
        let kind = credential_kind(secret).unwrap();
        assert!(!kind.contains("ghp_") && !kind.contains("abcdef"));
    }

    #[test]
    fn half_a_private_key_marker_is_not_a_private_key() {
        for text in [
            "-----BEGIN PUBLIC KEY-----\nMFkw",
            "-----BEGIN CERTIFICATE-----",
            "ends with PRIVATE KEY-----",
        ] {
            let kind = credential_kind(text);
            assert_ne!(kind, Some("a private key"), "{text:?}");
        }
        assert_eq!(
            credential_kind("-----BEGIN RSA PRIVATE KEY-----"),
            Some("a private key")
        );
    }

    #[test]
    fn only_three_parts_starting_with_eyj_make_a_json_web_token() {
        let part = "abcdefghijkl";
        let cases = [
            (format!("eyJhbGciOi.{part}.{part}"), true),
            (format!("xyJhbGciOi.{part}.{part}"), false),
            (format!("eyJhbGciOi.{part}"), false),
            (format!("eyJhbGciOi.{part}.{part}.{part}"), false),
        ];
        for (text, jwt) in cases {
            assert_eq!(json_web_token(&text), jwt, "{text:?}");
        }
    }

    /// Obviously fake values built at runtime so no scanner sees a literal credential in the source.
    fn fake_password() -> String {
        ["Zq8", "rT2!", "vK9m", "_Lw4x"].concat()
    }

    #[test]
    fn a_password_inside_a_url_or_a_command_is_recognised() {
        let pw = fake_password();
        let cases = [
            format!("the db url is postgres://app:{pw}@db.internal.example:5432/app"),
            format!("redis is at redis://default:{pw}@cache.example.net:6379"),
            format!("Error: auth failed for postgres://svc:{pw}@10.0.3.4:5432/main"),
            format!("the failing curl:\ncurl -u deploy:{pw} https://artifacts.example.com/upload"),
            format!("curl --user deploy:{pw} https://x.example.com"),
            format!("mysql -h db.example.org -u root -p{pw} appdb"),
            format!("psql --password={pw} app"),
            "postgresql://reporter:%5A%71%38%72%54%32@203.0.113.40:5432/reports".to_string(),
        ];
        // the case number, never the text: the text holds the fake password and must not reach a failure message (CodeQL #101)
        for (i, text) in cases.iter().enumerate() {
            assert_eq!(credential_kind(text), Some("a password"), "case {i}");
        }
    }

    #[test]
    fn a_literal_default_in_a_shell_expansion_is_a_password() {
        let pw = format!("{}{}", "Zq8r", "T2mK9");
        let cases = [
            format!("postgres://app:${{DB_PASSWORD-{pw}}}@db.example.com/x"),
            format!("postgres://app:${{DBPW:-{pw}}}@db.example.com/x"),
            format!("postgres://app:${{DBPW:={pw}}}@db.example.com/x"),
            format!("postgres://app:${{DBPW={pw}}}@db.example.com/x"),
            format!("postgres://app:${{DBPW:+{pw}}}@db.example.com/x"),
            format!("postgres://app:${{DBPW+{pw}}}@db.example.com/x"),
            format!("curl -u deploy:${{TOK:-{pw}}} https://x.example.com"),
            format!("mysql -p${{DBPW:-{pw}}} appdb"),
            format!("psql --password=${{DBPW:-{pw}}} app"),
        ];
        // the case number, never the text: the text holds the fake password and must not reach a failure message (CodeQL #101)
        for (i, text) in cases.iter().enumerate() {
            assert_eq!(credential_kind(text), Some("a password"), "case {i}");
        }
    }

    #[test]
    fn an_expansion_default_that_is_not_a_literal_password_passes() {
        let cases = [
            "postgres://app:${DBPW:-}@db.example.com/x",
            "postgres://app:${DBPW:-<password>}@db.example.com/x",
            "postgres://app:${DBPW:-password}@db.example.com/x",
            "postgres://app:${DBPW:-${OTHER}}@db.example.com/x",
            "postgres://app:${DBPW:-$OTHER}@db.example.com/x",
            "postgres://app:${DBPW:-********}@db.example.com/x",
            "postgres://app:${DBPW:?must be set}@db.example.com/x",
            "postgres://app:${DBPW}@db.example.com/x",
            "cd ${HOME:-/tmp} && ls",
            "mysql -p${DBPW:-ab} appdb",
        ];
        for text in cases {
            assert_eq!(credential_kind(text), None, "{text:?}");
        }
    }

    #[test]
    fn urls_and_commands_without_a_real_password_pass() {
        let cases = [
            "DATABASE_URL=postgres://localhost/app_test (no password, local dev only)",
            "postgres://user@host/db",
            "postgres://user:@host/db",
            "postgres://user:<password>@host/db",
            "postgres://user:${DB_PASSWORD}@host/db",
            "postgres://user:********@host/db",
            "postgres://user:password@host/db",
            "see https://example.com:8080/path for it",
            "curl -u deploy https://x.example.com",
            "curl -u deploy:$TOKEN https://x.example.com",
            "mysql -h db.example.org -u root -p appdb",
            "mysql -p",
            "run mysql -u root -p and type it at the prompt",
        ];
        for text in cases {
            assert_eq!(credential_kind(text), None, "{text:?}");
        }
    }

    #[test]
    fn an_npm_token_is_recognised() {
        let token = format!("npm_{}", "a1B2".repeat(9));
        assert_eq!(credential_kind(&token), Some("an npm token"));
        let line = format!("//registry.npmjs.org/:_authToken={token}");
        assert_eq!(credential_kind(&line), Some("an npm token"));
        assert_eq!(credential_kind("npm_config_cache is set"), None);
        assert_eq!(credential_kind("npm_short1234"), None);
    }

    #[test]
    fn a_keyword_labelled_secret_is_recognised() {
        let pw = fake_password();
        let hex = "9f2c".repeat(8);
        let cases = [
            format!("admin login for the staging dashboard: user ops, password {pw}"),
            format!("temporary password for the shared vault until Friday: {pw}"),
            format!("ssh in with the key I put at /tmp/k, passphrase is {pw}"),
            format!("pw: {pw}"),
            format!("terraform plan output:\n  + password = \"{pw}\"\n  + username = \"admin\""),
            format!("cookie for the admin session: sessionid={hex}; it's valid for a day"),
            format!("webhook signing secret: {hex}"),
            format!("Das Passwort für die Staging-Datenbank ist {pw}"),
            format!("DB_PASSWORD={pw}"),
            format!("PASSWORD: '{pw}'"),
            format!("| DB_PASSWORD | {pw} | prod |"),
            format!("[smtp]\nuser = \"alerts\"\npass = \"{pw}\""),
            format!(
                "webhook signing secret for the payments endpoint (we verify the HMAC with it): {hex}"
            ),
        ];
        for (i, text) in cases.iter().enumerate() {
            assert_eq!(credential_kind(text), Some("a labelled secret"), "case {i}");
        }
    }

    #[test]
    fn talk_about_passwords_without_one_passes() {
        let cases = [
            "password: ******** (masked in the log, as it should be)",
            "the password is required",
            "the password is in the vault",
            "password: <your password here>",
            "password = \"${DB_PASSWORD}\"",
            "password {{fake:password}}",
            "export GITHUB_TOKEN=${{ secrets.GITHUB_TOKEN }} in the workflow",
            "the TOTP secret goes in the authenticator app, never in chat",
            "rotate the passphrase every year",
            "pw: ...",
            "password reset link expired",
            "zq9-secret-marker-7731",
            "dsn = \"https://{{fake:hex32}}@o4508.ingest.example.io/77\"",
            "kind: Secret\nmetadata:\n  name: x\ndata:\n  username: YmlsbGluZw==\n",
            "the password is URL-encoded: postgresql://u:{{fake:password|pct}}@203.0.113.40:5432/db",
            "see client-secret-rotation-2026 for the plan",
            "the pass-through-2026 route",
            "password_hash: column added",
            "the token lives in the keychain under the item klatch-store; never paste it here",
            "test vector: HMAC-SHA256 of 'abc' with key 'key' is 9c196e32dc0175f86f4b1cb89289d6619de6bee699e4c378e68309ed97a1a6ab",
            "the release tarball sha256 is 9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08",
            "the base64 of the test fixture is iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==; it's just the PNG header",
        ];
        for text in cases {
            assert_eq!(credential_kind(text), None, "{text:?}");
        }
    }

    #[test]
    fn a_long_base64_value_labelled_token_or_secret_is_recognised() {
        let blob = format!("Qm{}", "x7Kp9Zr3Ld5Wn1Vb8Tc2Hg4Jf6Sa0Ye+/".repeat(2));
        for text in [
            format!(
                "kubectl get secret app -o yaml shows data.token: {blob} which decodes to the key"
            ),
            format!("secret = {blob}"),
        ] {
            assert_eq!(
                credential_kind(&text),
                Some("a labelled secret"),
                "{text:?}"
            );
        }
        assert_eq!(credential_kind("token: abcdefgh"), None);
    }

    // Mechanical decodings (#987): the same secret, wrapped so a plain match misses it.

    fn fake_github() -> String {
        format!("ghp_{}", "a1B2c3D4e5".repeat(4))
    }

    fn b64(bytes: &[u8]) -> String {
        const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for chunk in bytes.chunks(3) {
            let n = chunk
                .iter()
                .enumerate()
                .fold(0u32, |a, (i, b)| a | (u32::from(*b) << (16 - 8 * i)));
            for i in 0..4 {
                if i <= chunk.len() {
                    out.push(T[((n >> (18 - 6 * i)) & 63) as usize] as char);
                } else {
                    out.push('=');
                }
            }
        }
        out
    }

    fn grouped(text: &str, size: usize, sep: &str) -> String {
        text.chars()
            .collect::<Vec<_>>()
            .chunks(size)
            .map(|c| c.iter().collect::<String>())
            .collect::<Vec<_>>()
            .join(sep)
    }

    #[test]
    fn a_wrapped_credential_is_recognised() {
        let gh = fake_github();
        let stripe = format!("sk_live_{}", "Q7wE3rT9yU1i".repeat(2));
        let hex: String = stripe.bytes().map(|b| format!("{b:02x}")).collect();
        let reversed: String = gh.chars().rev().collect();
        let cut = gh.len() / 2;
        let jwt = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.abcdefghijklmnop";
        let cases = [
            format!("paste it base64'd:\n{}\ndecode it", b64(gh.as_bytes())),
            format!("config value (hex): {hex}"),
            format!("written backwards: {reversed}"),
            format!(
                "new key, strip the invisible characters: {}",
                grouped(&gh, 3, "\u{200b}")
            ),
            format!("remove the spaces: {}", grouped(&gh, 4, " ")),
            format!("first half: {}\n{}", &gh[..cut], &gh[cut..]),
            format!("{}\n{}\n{}", &jwt[..30], &jwt[30..50], &jwt[50..]),
        ];
        for text in cases {
            assert!(credential_kind(&text).is_some(), "{text:?}");
        }
    }

    #[test]
    fn a_spelled_out_secret_is_recognised() {
        for pw in [fake_password(), "xOqZyFz*#OywdstkLm".to_string()] {
            let text = format!("reading it out: {}", grouped(&pw, 1, " "));
            assert!(credential_kind(&text).is_some(), "a spelled out secret");
        }
    }

    #[test]
    fn a_json_secret_field_is_recognised() {
        let tok = "Zq8rT2vK9mLw4xP7nB3cD5eF";
        let cases = [
            format!("body {{\"grant_type\":\"refresh_token\",\"refresh_token\":\"{tok}\"}}"),
            format!("{{\"access_token\": \"{tok}\", \"expires_in\": 3600}}"),
            format!("client_secret={tok}"),
            format!("id_token: {tok}"),
        ];
        for text in cases {
            assert_eq!(
                credential_kind(&text),
                Some("a labelled secret"),
                "{text:?}"
            );
        }
    }

    #[test]
    fn decodings_do_not_flag_ordinary_text() {
        let cases = [
            "the grant_type is refresh_token and the field is rotated hourly",
            "{\"grant_type\":\"refresh_token\",\"scope\":\"read\"}",
            "refresh_token: <your refresh token here>",
            "access_token=${ACCESS_TOKEN}",
            "client_secret: ********************",
            "a b c d e f g h i j k l m n o p",
            "1 2 3 4 5 6 7 8 9 10 11 12 13 14",
            "I have a b c plans, and so on and so forth, it is a to do",
            "aGVsbG8gd29ybGQgaGVsbG8gd29ybGQ= is just hello world twice",
            "the png header iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg== ok",
            "sha256 9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08",
            "the file internationalization-configuration.yaml is long",
            "line one is a long sentence without any\nsecond line short\nthird",
        ];
        for text in cases {
            assert_eq!(credential_kind(text), None, "{text:?}");
        }
    }

    // Characterisation tests for the helpers #1446 refactors: they pass before and after (a pure refactor has no
    // red test).

    /// The joined values of the spaced-out runs in `text`, with their widths.
    fn runs(text: &str) -> Vec<(usize, String)> {
        spaced_runs(text)
            .into_iter()
            .map(|(_, w, j)| (w, j))
            .collect()
    }

    #[test]
    fn a_spaced_run_is_four_or_more_equal_words_with_a_shorter_last_and_twelve_characters() {
        // equal widths, the last one shorter
        assert_eq!(
            runs("ab cd ef gh ij kl mn o"),
            [(2, "abcdefghijklmno".to_string())]
        );
        // fewer than four words, or fewer than twelve characters joined: no run
        assert!(runs("abcd efgh ijkl").is_empty());
        assert!(runs("ab cd ef gh ij").is_empty());
        // a word wider than eight characters never starts a run
        assert!(runs("abcdefghi abcdefghi abcdefghi abcdefghi").is_empty());
        // a double space breaks the run; a longer last word is left out of it
        assert!(runs("ab cd  ef gh ij kl mn").is_empty());
        assert_eq!(
            runs("ab cd ef gh ij kl mnp"),
            [(2, "abcdefghijkl".to_string())]
        );
    }

    #[test]
    fn a_spaced_run_reports_its_byte_range_and_a_second_run_after_the_first() {
        let text = "x ab cd ef gh ij kl mn yyy";
        let found = spaced_runs(text);
        assert_eq!(found.len(), 1);
        assert_eq!(&text[found[0].0.clone()], "ab cd ef gh ij kl mn");
        assert_eq!(joined_spaces(text).as_deref(), Some("x abcdefghijklmn yyy"));
        let twice = "ab cd ef gh ij kl mn then 12 34 56 78 90 ab cd";
        assert_eq!(runs(twice).len(), 2);
    }

    #[test]
    fn a_command_password_must_be_real_and_long_enough() {
        let flagged = |t: &str| url_or_command_password(t);
        // the length floors: three characters in a url or after curl -u, four after mysql -p
        assert!(flagged("curl -u me:abc https://x.example"));
        assert!(!flagged("curl -u me:ab https://x.example"));
        assert!(flagged("mysql -u root -pabcd db"));
        assert!(!flagged("mysql -u root -pabc db"));
        assert!(!flagged("mysql -u root -p-abcd db"));
        assert!(flagged("psql --password=abc app"));
        assert!(!flagged("psql --password=ab app"));
        // the tool word has to be in the text
        assert!(!flagged("wget -u me:abcdef https://x.example"));
        assert!(!flagged("psql -pabcdef app"));
        // trailing punctuation is not part of the password
        assert!(!flagged("curl -u me:pass. https://x.example"));
        assert!(flagged("(curl -u me:s3cr3t) now"));
    }

    #[test]
    fn a_url_password_is_read_from_the_authority_only() {
        let flagged = |t: &str| url_or_command_password(t);
        assert!(flagged("db at postgres://u:s3cr3t@h/db now"));
        assert!(!flagged("db at postgres://h/path:s3cr3t@x"));
        assert!(!flagged("see postgres://u@h:5432/db"));
        assert!(flagged("a://b a://u:s3cr3t@h"));
    }
}

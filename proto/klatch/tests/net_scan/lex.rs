//! The tokenizer of the scanner: comments removed, string, raw string and char literals kept as single tokens, raw
//! identifiers read as their name, and the small token helpers every rule reads with.

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    Id(String),
    Str(String),
    Num,
    P(char),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tok {
    pub kind: Kind,
    /// The line of the token, starting at 1.
    pub line: usize,
    /// Whether the token is a raw identifier (`r#fn`): its `kind` is the name without the `r#`, and it is never a keyword.
    pub raw: bool,
}

/// What rustc reads as white space: `Pattern_White_Space`, that is U+0009 to U+000D, U+0020, U+0085, U+200E, U+200F,
/// U+2028 and U+2029. Not `char::is_whitespace`: that has U+00A0 and more, and lacks the two direction marks, which rustc
/// skips like a space (`libc\u{200e}::socket` is `libc::socket`).
pub fn is_rust_whitespace(c: char) -> bool {
    matches!(
        c,
        '\u{9}'..='\u{d}' | ' ' | '\u{85}' | '\u{200e}' | '\u{200f}' | '\u{2028}' | '\u{2029}'
    )
}

/// The length in characters of a shebang line at the start of the source, which rustc ignores: `#!` that is not the start
/// of an inner attribute (`#![`, with white space allowed after the bang), and the rest of that first line. 0 if none.
fn shebang_len(c: &[char]) -> usize {
    if c.first() != Some(&'#') || c.get(1) != Some(&'!') {
        return 0;
    }
    let mut j = 2;
    while c.get(j).is_some_and(|x| is_rust_whitespace(*x)) {
        j += 1;
    }
    if c.get(j) == Some(&'[') {
        return 0;
    }
    c.iter().position(|x| *x == '\n').unwrap_or(c.len())
}

fn is_id_start(c: char) -> bool {
    c.is_alphabetic() || c == '_'
}

fn is_id_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The ASCII letter or digit that `c` normalises to, or `c` itself (#1790 item 9). rustc reads an identifier in NFC, so
/// `SOC\u{212A}_STREAM` (U+212A KELVIN SIGN, canonically the capital K) is `SOCK_STREAM` to it, and a match on the raw
/// characters misses it. The scanner has no normalisation table, and over-folding is the safe side (a lookalike that is
/// a different identifier to rustc only makes a finding more likely), so this also folds the compatibility lookalikes of
/// ASCII (NFKC): fullwidth forms, the long s, circled letters and the mathematical alphanumerics.
fn fold_lookalike(c: char) -> char {
    let cp = c as u32;
    let from = |base: u32, ascii: u8, n: u32| {
        char::from(ascii + u8::try_from((cp - base) % n).unwrap_or(0))
    };
    match cp {
        0x212A => 'K',
        0x017F => 's',
        0xFF21..=0xFF3A => from(0xFF21, b'A', 26),
        0xFF41..=0xFF5A => from(0xFF41, b'a', 26),
        0xFF10..=0xFF19 => from(0xFF10, b'0', 10),
        0x24B6..=0x24CF => from(0x24B6, b'A', 26),
        0x24D0..=0x24E9 => from(0x24D0, b'a', 26),
        // bold, italic, script, fraktur, double-struck, sans, monospace: thirteen runs of A-Z then a-z
        0x1D400..=0x1D6A3 => {
            let i = (cp - 0x1D400) % 52;
            if i < 26 {
                char::from(b'A' + i as u8)
            } else {
                char::from(b'a' + (i - 26) as u8)
            }
        }
        0x1D7CE..=0x1D7FF => from(0x1D7CE, b'0', 10),
        _ => c,
    }
}

/// Whether the two characters at `i` are `a` then `b`.
fn pair_at(c: &[char], i: usize, a: char, b: char) -> bool {
    c.get(i) == Some(&a) && c.get(i + 1) == Some(&b)
}

/// The index after the end of the identifier characters that start at `i`.
fn id_end(c: &[char], mut i: usize) -> usize {
    while i < c.len() && is_id_char(c[i]) {
        i += 1;
    }
    i
}

/// The index after a nested block comment that starts at `i` (with `/*`), or the end of the source if it never closes.
fn block_comment_end(c: &[char], mut i: usize) -> usize {
    let mut depth = 0;
    while i < c.len() {
        if pair_at(c, i, '/', '*') {
            depth += 1;
            i += 2;
        } else if pair_at(c, i, '*', '/') {
            depth -= 1;
            i += 2;
            if depth == 0 {
                break;
            }
        } else {
            i += 1;
        }
    }
    i
}

/// The index after a comment that starts at `i` (a line comment stops before its newline), or `None` if none starts there.
fn comment_end(c: &[char], i: usize) -> Option<usize> {
    if pair_at(c, i, '/', '/') {
        Some(
            c[i..]
                .iter()
                .position(|x| *x == '\n')
                .map_or(c.len(), |n| i + n),
        )
    } else if pair_at(c, i, '/', '*') {
        Some(block_comment_end(c, i))
    } else {
        None
    }
}

/// The index of the quote that closes a string whose text starts at `i` (a backslash escapes the next character), or the
/// end of the source if it never closes.
fn string_close(c: &[char], mut i: usize) -> usize {
    while i < c.len() && c[i] != '"' {
        if c[i] == '\\' && i + 1 < c.len() {
            i += 1;
        }
        i += 1;
    }
    i
}

/// The index after a char literal (`'x'`, `'\n'`, `'\u{..}'`) that starts at `i`, or after the lone quote of a lifetime.
fn char_literal_end(c: &[char], i: usize) -> usize {
    if c.get(i + 1) == Some(&'\\') {
        // an escape: the character after the backslash is part of it, whatever it is (`'\''`, `'\\'`, `'\u{..}'`)
        let mut j = i + 3;
        while j < c.len() && c[j] != '\'' {
            j += 1;
        }
        (j + 1).min(c.len())
    } else if c.get(i + 2) == Some(&'\'') {
        i + 3
    } else {
        i + 1
    }
}

/// A raw string (`r"..."`, `r#"..."#`, `br"..."`) starting at `i`: the index after it and its text.
///
/// `unclosed` is the smallest number of hashes for which a search already found no closer in the rest of the source
/// (`usize::MAX` at the start); the callers read forward only, so such a search is never repeated and a source of many
/// unterminated openers is read in linear time (#1787). A closer of `m` hashes holds one of fewer, so no closer of `n`
/// hashes means none of `m >= n` either.
fn raw_string_at(c: &[char], i: usize, unclosed: &mut usize) -> Option<(usize, String)> {
    let (start, hashes) = raw_string_open(c, i)?;
    if hashes >= *unclosed {
        return None;
    }
    let found = (start..c.len())
        .find(|&j| c[j] == '"' && (0..hashes).all(|k| c.get(j + 1 + k) == Some(&'#')));
    let Some(close) = found else {
        *unclosed = hashes;
        return None;
    };
    Some((close + 1 + hashes, c[start..close].iter().collect()))
}

/// The opening of a raw string at `i` (`r"`, `r#"`, `br##"`, `cr"`, not inside an identifier): the index where its text
/// starts and its number of hashes.
fn raw_string_open(c: &[char], i: usize) -> Option<(usize, usize)> {
    if i > 0 && is_id_char(c[i - 1]) {
        return None;
    }
    let r = if matches!(c.get(i), Some('b' | 'c')) {
        i + 1
    } else {
        i
    };
    if c.get(r) != Some(&'r') {
        return None;
    }
    let hashes = c[r + 1..].iter().take_while(|x| **x == '#').count();
    let quote = r + 1 + hashes;
    (c.get(quote) == Some(&'"')).then_some((quote + 1, hashes))
}

/// The index after a string, raw string or char literal (or the lone quote of a lifetime) that starts at `i`, as
/// `strip_comments` copies them; `None` if none starts there.
fn literal_end(c: &[char], i: usize, unclosed: &mut usize) -> Option<usize> {
    if c[i] == '"' {
        Some((string_close(c, i + 1) + 1).min(c.len()))
    } else if let Some((end, _)) = raw_string_at(c, i, unclosed) {
        Some(end)
    } else if c[i] == '\'' {
        Some(char_literal_end(c, i))
    } else {
        None
    }
}

/// Push a blank for each character of `text`, keeping its newlines.
fn blank(out: &mut String, text: &[char]) {
    out.extend(text.iter().map(|x| if *x == '\n' { '\n' } else { ' ' }));
}

fn newlines(text: &[char]) -> usize {
    text.iter().filter(|x| **x == '\n').count()
}

/// The source with every comment replaced by spaces (newlines kept, so line numbers hold). Strings, raw strings and char
/// literals are left as they are, and a `//` inside one is not a comment.
pub fn strip_comments(src: &str) -> String {
    let c: Vec<char> = src.chars().collect();
    let mut out = String::with_capacity(src.len());
    // a shebang is not code: blank it like a comment
    let mut i = shebang_len(&c);
    blank(&mut out, &c[..i]);
    let mut unclosed = usize::MAX;
    while i < c.len() {
        if let Some(end) = comment_end(&c, i) {
            blank(&mut out, &c[i..end]);
            i = end;
        } else {
            let end = literal_end(&c, i, &mut unclosed).unwrap_or(i + 1);
            out.extend(&c[i..end]);
            i = end;
        }
    }
    out
}

/// The state of one run of `tokenize`: the characters, the position, the line and the tokens so far.
struct Lexer {
    c: Vec<char>,
    i: usize,
    line: usize,
    out: Vec<Tok>,
    /// See `raw_string_at`.
    unclosed: usize,
}

impl Lexer {
    fn push(&mut self, kind: Kind, line: usize) {
        self.out.push(Tok {
            kind,
            line,
            raw: false,
        });
    }

    /// The readers, in the order they are tried: each reads what starts at the position or returns false.
    const READERS: [fn(&mut Lexer) -> bool; 9] = [
        Lexer::space,
        Lexer::comment,
        Lexer::raw_string,
        Lexer::string,
        Lexer::byte_char,
        Lexer::char_or_lifetime,
        Lexer::ident,
        Lexer::number,
        Lexer::punct,
    ];

    /// Read one token, or skip one white space character or one comment, at the position (`punct` reads anything).
    fn step(&mut self) {
        for read in Self::READERS {
            if read(self) {
                return;
            }
        }
    }

    fn space(&mut self) -> bool {
        let ch = self.c[self.i];
        if ch == '\n' {
            self.line += 1;
        } else if !is_rust_whitespace(ch) {
            return false;
        }
        self.i += 1;
        true
    }

    fn comment(&mut self) -> bool {
        let Some(end) = comment_end(&self.c, self.i) else {
            return false;
        };
        self.line += newlines(&self.c[self.i..end]);
        self.i = end;
        true
    }

    fn raw_string(&mut self) -> bool {
        let Some((end, text)) = raw_string_at(&self.c, self.i, &mut self.unclosed) else {
            return false;
        };
        self.push(Kind::Str(text), self.line);
        self.line += newlines(&self.c[self.i..end]);
        self.i = end;
        true
    }

    /// A string, a byte string or a C string, at the line where it starts.
    fn string(&mut self) -> bool {
        let ch = self.c[self.i];
        let start = if ch == '"' {
            self.i + 1
        } else if matches!(ch, 'b' | 'c') && self.c.get(self.i + 1) == Some(&'"') {
            self.i + 2
        } else {
            return false;
        };
        let close = string_close(&self.c, start);
        let text = &self.c[start..close];
        let (s, lines) = (text.iter().collect(), newlines(text));
        self.push(Kind::Str(s), self.line);
        self.line += lines;
        self.i = close + 1;
        true
    }

    fn byte_char(&mut self) -> bool {
        let i = self.i;
        if self.c[i] != 'b' || self.c.get(i + 1) != Some(&'\'') {
            return false;
        }
        let end = char_literal_end(&self.c, i + 1);
        if end <= i + 2 {
            return false;
        }
        self.push(Kind::Num, self.line);
        self.i = end;
        true
    }

    fn char_or_lifetime(&mut self) -> bool {
        if self.c[self.i] != '\'' {
            return false;
        }
        let end = char_literal_end(&self.c, self.i);
        if end > self.i + 1 {
            self.push(Kind::Num, self.line);
            self.i = end;
        } else {
            // a lifetime: the quote and its name are not a path segment
            self.i = id_end(&self.c, self.i + 1);
        }
        true
    }

    /// An identifier; a raw identifier `r#name` reads as `name`.
    fn ident(&mut self) -> bool {
        if !is_id_start(self.c[self.i]) {
            return false;
        }
        let start = self.i;
        let mut end = id_end(&self.c, start);
        let raw = end == start + 1
            && self.c[start] == 'r'
            && self.c.get(end) == Some(&'#')
            && self.c.get(end + 1).is_some_and(|x| is_id_start(*x));
        let from = if raw { end + 1 } else { start };
        if raw {
            end = id_end(&self.c, from);
        }
        let word = self.c[from..end]
            .iter()
            .copied()
            .map(fold_lookalike)
            .collect();
        self.push(Kind::Id(word), self.line);
        if let Some(last) = self.out.last_mut() {
            last.raw = raw;
        }
        self.i = end;
        true
    }

    fn number(&mut self) -> bool {
        if !self.c[self.i].is_ascii_digit() {
            return false;
        }
        self.i = id_end(&self.c, self.i);
        self.push(Kind::Num, self.line);
        true
    }

    fn punct(&mut self) -> bool {
        self.push(Kind::P(self.c[self.i]), self.line);
        self.i += 1;
        true
    }
}

/// The tokens of Rust source: identifiers (a raw identifier `r#name` reads as `name`), strings, numbers and every other
/// character on its own. Comments are gone.
pub fn tokenize(src: &str) -> Vec<Tok> {
    let c: Vec<char> = src.chars().collect();
    // a first-line shebang is skipped like rustc does
    let i = shebang_len(&c);
    let mut lx = Lexer {
        c,
        i,
        line: 1,
        out: Vec::new(),
        unclosed: usize::MAX,
    };
    while lx.i < lx.c.len() {
        lx.step();
    }
    lx.out
}

/// The identifier at token `k`, if it is one.
pub(super) fn id(t: &[Tok], k: usize) -> Option<&str> {
    match t.get(k) {
        Some(Tok {
            kind: Kind::Id(s), ..
        }) => Some(s.as_str()),
        _ => None,
    }
}

/// The identifier at `k` when it is a plain one, `None` for a raw identifier: the word to compare with a keyword (`fn`,
/// `const`, `unsafe`), since `r#fn` is a name and never a keyword (#1896).
pub(super) fn kw(t: &[Tok], k: usize) -> Option<&str> {
    match t.get(k) {
        Some(x) if !x.raw => id(t, k),
        _ => None,
    }
}

/// The text of the string at token `k`, if it is one.
pub(super) fn str_at(t: &[Tok], k: usize) -> Option<&str> {
    match t.get(k) {
        Some(Tok {
            kind: Kind::Str(s), ..
        }) => Some(s.as_str()),
        _ => None,
    }
}

pub(super) fn is_p(t: &[Tok], k: usize, c: char) -> bool {
    matches!(t.get(k), Some(Tok { kind: Kind::P(x), .. }) if *x == c)
}

pub(super) fn is_sep(t: &[Tok], k: usize) -> bool {
    is_p(t, k, ':') && is_p(t, k + 1, ':')
}

/// The first index from `from` on where the punctuation `c` stands.
pub(super) fn next_p(t: &[Tok], from: usize, c: char) -> Option<usize> {
    (from..t.len()).find(|&j| is_p(t, j, c))
}

/// Whether token `k` is the keyword of a `type` item (not a `.type` field or method).
pub(super) fn type_item_at(t: &[Tok], k: usize) -> bool {
    id(t, k) == Some("type") && !is_p(t, k.wrapping_sub(1), '.')
}

/// The index of the token that closes the group opened at `open`.
pub(super) fn close_of(t: &[Tok], open: usize) -> usize {
    let mut depth = 0i32;
    for (k, tok) in t.iter().enumerate().skip(open) {
        match tok.kind {
            Kind::P('(' | '[' | '{') => depth += 1,
            Kind::P(')' | ']' | '}') => {
                depth -= 1;
                if depth == 0 {
                    return k;
                }
            }
            _ => {}
        }
    }
    t.len().saturating_sub(1)
}

/// The index of the token that closes the group opened at `open`, or `None` when it is never closed (a source that is not
/// valid Rust).
pub(super) fn close_checked(t: &[Tok], open: usize) -> Option<usize> {
    let close = close_of(t, open);
    let want = match t.get(open).map(|x| &x.kind) {
        Some(Kind::P('(')) => ')',
        Some(Kind::P('[')) => ']',
        Some(Kind::P('{')) => '}',
        _ => return None,
    };
    (close > open && is_p(t, close, want)).then_some(close)
}

/// Whether the tokens from `k` on are exactly `want`, each as `kind_text` writes it (an identifier or one punctuation
/// character; a string is written with its quotes, so it never matches a bare word).
pub(super) fn tokens_are(t: &[Tok], k: usize, want: &[&str]) -> bool {
    want.iter()
        .enumerate()
        .all(|(n, w)| t.get(k + n).is_some_and(|x| kind_text(&x.kind) == *w))
}

pub(super) fn kind_text(k: &Kind) -> String {
    match k {
        Kind::Id(s) => s.clone(),
        Kind::Str(s) => format!("\"{s}\""),
        Kind::Num => "0".to_string(),
        Kind::P(c) => c.to_string(),
    }
}

/// The identifiers of the source with their lines (strings and comments are not identifiers).
pub fn ids(src: &str) -> Vec<(usize, String)> {
    tokenize(src)
        .into_iter()
        .filter_map(|t| match t.kind {
            Kind::Id(s) => Some((t.line, s)),
            _ => None,
        })
        .collect()
}

/// The strings of the source (the text between the quotes, as written).
pub fn strings(src: &str) -> Vec<String> {
    tokenize(src)
        .into_iter()
        .filter_map(|t| match t.kind {
            Kind::Str(s) => Some(s),
            _ => None,
        })
        .collect()
}

/// The brackets of a Rust source balance token by token; a lexer that is out of step hides or invents some. The token
/// counts of `{`, `(` and `[` must equal those of their closers.
pub fn brackets_balance(src: &str) -> bool {
    let (mut c, mut p, mut b) = (0i64, 0i64, 0i64);
    for t in tokenize(src) {
        match t.kind {
            Kind::P('{') => c += 1,
            Kind::P('}') => c -= 1,
            Kind::P('(') => p += 1,
            Kind::P(')') => p -= 1,
            Kind::P('[') => b += 1,
            Kind::P(']') => b -= 1,
            _ => {}
        }
    }
    c == 0 && p == 0 && b == 0
}

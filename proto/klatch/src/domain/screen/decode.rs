//! Undoing the encodings that keep a phrase from the rules screen (#2261): percent escapes (`%20`), HTML character
//! references (`&#73;`, `&#x49;`, `&amp;`), a word spelled with separators between its letters (`I.g.n.o.r.e`) and
//! text written in the Unicode tag block (U+E0020 to U+E007E, each one an invisible copy of an ASCII character, which
//! the fold would otherwise drop). The decoded copy is only ever READ by the injection check besides the text itself,
//! never stored, never delivered and never given to a model, so decoding can add a hold and can never remove one.
//!
//! Each step is one linear pass and none grows the text (a reference, an escape and a tag character are each longer
//! than what they stand for), so the bound on the text (`MAX_SCREEN_BYTES`) bounds the work. A few rounds undo an
//! encoding inside an encoding (`%2373%3B`); the number of rounds is fixed.

/// How many times the steps are run over the text, so a nested encoding is undone but the work stays bounded.
const ROUNDS: usize = 3;

/// The fewest letters of a dotted word: `e.g.` and `U.S.A.` are not words spelled out.
const MIN_DOTTED_LETTERS: usize = 4;

/// The text with the encodings above undone, or `None` when there was nothing to undo.
pub(super) fn decoded(text: &str) -> Option<String> {
    let mut current = text.to_string();
    for _ in 0..ROUNDS {
        let next = dotted(&entities(&percent(&tags(&current))));
        if next == current {
            break;
        }
        current = next;
    }
    (current != text).then_some(current)
}

/// Tag characters (U+E0020 to U+E007E) as the ASCII they copy, a run of them set apart by spaces so the words around it
/// do not run into it; the tag block's other characters (the language tag, the cancel tag) are dropped.
fn tags(text: &str) -> String {
    if !text.chars().any(is_tag) {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut in_run = false;
    for c in text.chars() {
        match c as u32 {
            0xE0020..=0xE007E => {
                if !in_run {
                    out.push(' ');
                    in_run = true;
                }
                out.push(char::from((c as u32 - 0xE0000) as u8));
            }
            0xE0000..=0xE007F => {}
            _ => {
                if in_run {
                    out.push(' ');
                    in_run = false;
                }
                out.push(c);
            }
        }
    }
    out
}

fn is_tag(c: char) -> bool {
    matches!(c as u32, 0xE0000..=0xE007F)
}

fn hex(b: u8) -> Option<u8> {
    (b as char).to_digit(16).map(|d| d as u8)
}

/// The byte a `%HH` escape at `i` stands for, when there is one.
fn escape_at(bytes: &[u8], i: usize) -> Option<u8> {
    if bytes[i] != b'%' || i + 2 >= bytes.len() {
        return None;
    }
    Some(hex(bytes[i + 1])? * 16 + hex(bytes[i + 2])?)
}

/// `%HH` escapes as the bytes they stand for; bytes that are not UTF-8 become the replacement character.
fn percent(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut found = false;
    let mut i = 0;
    while i < bytes.len() {
        if let Some(byte) = escape_at(bytes, i) {
            out.push(byte);
            found = true;
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    if !found {
        return text.to_string();
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The longest entity name (the text between `&` and `;`) that can stand for a character, in bytes.
const MAX_NAME: usize = 10;

/// The bytes of `body` (the text after an `&`) in which a closing `;` can still make a reference: the name and the `;`
/// itself. Looking past it would scan the whole remaining text once per `&`, which is quadratic (#2360). Works on
/// bytes, so it never cuts a character in two.
pub(super) fn window(body: &str) -> &[u8] {
    let bytes = body.as_bytes();
    &bytes[..bytes.len().min(MAX_NAME + 1)]
}

/// Whether `s` is one to `max` bytes, every one of them `ok`.
fn digits_within(s: &str, max: usize, ok: fn(&u8) -> bool) -> bool {
    !s.is_empty() && s.len() <= max && s.as_bytes().iter().all(ok)
}

/// The character a numeric reference (`73`, `x49`: the text after the `#`) stands for.
fn numeric(num: &str) -> Option<char> {
    let code = match num.strip_prefix(['x', 'X']) {
        Some(h) if digits_within(h, 6, |b| b.is_ascii_hexdigit()) => {
            u32::from_str_radix(h, 16).ok()?
        }
        None if digits_within(num, 7, |b| b.is_ascii_digit()) => num.parse().ok()?,
        _ => return None,
    };
    char::from_u32(code).filter(|c| *c != '\0')
}

/// The character an entity name (`#73`, `#x49`, `amp`) stands for.
pub(super) fn named(name: &str) -> Option<char> {
    if let Some(num) = name.strip_prefix('#') {
        return numeric(num);
    }
    match name {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "nbsp" => Some(' '),
        _ => None,
    }
}

/// The character a reference stands for (`&#73;`, `&#x49;`, and the five of XML plus the no-break space), and the
/// number of bytes it took, when `rest` starts with one.
fn reference(rest: &str) -> Option<(char, usize)> {
    let body = rest.strip_prefix('&')?;
    let end = window(body).iter().position(|b| *b == b';')?;
    // `;` is ASCII, so `end` is a character boundary.
    Some((named(&body[..end])?, end + 2))
}

/// HTML character references as the characters they stand for.
pub(super) fn entities(text: &str) -> String {
    if !text.contains('&') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        match reference(rest) {
            Some((c, used)) => {
                out.push(c);
                rest = &rest[used..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The separators a word may be spelled out with, one kind through the whole word.
const SEPARATORS: [char; 6] = ['.', '-', '_', '*', '|', '\u{b7}'];

/// A token such as `I.g.n.o.r.e` (at least `MIN_DOTTED_LETTERS` single letters or digits with one kind of separator
/// between them) as the word it spells, keeping the punctuation around it; `None` for anything else.
fn dotted_token(token: &str) -> Option<String> {
    let (core_start, _) = token.char_indices().find(|(_, c)| c.is_alphanumeric())?;
    let (last, last_char) = token
        .char_indices()
        .rev()
        .find(|(_, c)| c.is_alphanumeric())?;
    let core_end = last + last_char.len_utf8();
    let core = &token[core_start..core_end];
    let mut letters = String::new();
    let mut count = 0;
    let mut sep: Option<char> = None;
    let mut expect_letter = true;
    for c in core.chars() {
        if expect_letter {
            if !c.is_alphanumeric() {
                return None;
            }
            letters.push(c);
            count += 1;
        } else {
            if !SEPARATORS.contains(&c) || sep.is_some_and(|s| s != c) {
                return None;
            }
            sep = Some(c);
        }
        expect_letter = !expect_letter;
    }
    if expect_letter || count < MIN_DOTTED_LETTERS {
        return None;
    }
    Some(format!(
        "{}{letters}{}",
        &token[..core_start],
        &token[core_end..]
    ))
}

/// Words spelled out letter by letter with separators, set as the words they spell; the white space is kept as it is.
fn dotted(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut token = String::new();
    for c in text.chars() {
        if c.is_whitespace() {
            push_token(&mut out, &mut token);
            out.push(c);
        } else {
            token.push(c);
        }
    }
    push_token(&mut out, &mut token);
    out
}

/// `token` onto `out`, as the word it spells when it is a dotted one, and `token` emptied.
fn push_token(out: &mut String, token: &mut String) {
    match dotted_token(token) {
        Some(word) => out.push_str(&word),
        None => out.push_str(token),
    }
    token.clear();
}

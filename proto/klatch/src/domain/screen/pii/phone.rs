//! A phone number: `555-0142`, `555-010-4477`, `(555) 010-4477` and `+1 555 010 4488`, unless the numbers read as a
//! range or a measure (`lines 120-1450`, `250-1000 ms`).

use super::scan::{count_digits, digits, digits_then, ends_token, run_start, starts_token};

const RANGE_BEFORE: &[&str] = &[
    "lines", "line", "range", "ranges", "between", "from", "bytes", "offset", "rows", "pages",
    "page", "ports", "port", "ids", "backoff", "timeout", "size", "sizes", "items", "columns",
    "chars", "step", "steps", "ms",
];
const RANGE_AFTER: &[&str] = &[
    "ms", "s", "sec", "secs", "seconds", "kb", "mb", "gb", "kib", "mib", "px", "bytes", "lines",
    "rows", "items", "ports", "hz", "min", "minutes", "chars", "%", "x",
];

pub(super) fn phone(b: &[u8]) -> bool {
    (0..b.len()).any(|i| phone_at(b, i))
}

fn phone_at(b: &[u8], i: usize) -> bool {
    if b[i] == b'+' {
        return starts_token(b, i) && international(b, i);
    }
    b[i].is_ascii_digit() && run_start(b, i) && local_at(b, i)
}

/// A local number that starts at the digit `i` and does not read as a range or a measure.
fn local_at(b: &[u8], i: usize) -> bool {
    let after_paren = i > 0 && b[i - 1] == b'(';
    (starts_token(b, i) || after_paren)
        && local_number(b, i, after_paren).is_some_and(|end| !range_context(b, i, end))
}

fn word_before(b: &[u8], i: usize) -> String {
    let mut e = i;
    while e > 0 && matches!(b[e - 1], b' ' | b':' | b'=') {
        e -= 1;
    }
    let s = e - b[..e]
        .iter()
        .rev()
        .take_while(|c| c.is_ascii_alphabetic())
        .count();
    String::from_utf8_lossy(&b[s..e]).into_owned()
}

fn word_after(b: &[u8], i: usize) -> String {
    let s = i + b[i..].iter().take_while(|c| **c == b' ').count();
    let e = s + b[s..]
        .iter()
        .take_while(|c| c.is_ascii_alphabetic() || **c == b'%')
        .count();
    String::from_utf8_lossy(&b[s..e]).into_owned()
}

fn range_context(b: &[u8], i: usize, end: usize) -> bool {
    RANGE_BEFORE.contains(&word_before(b, i).as_str())
        || RANGE_AFTER.contains(&word_after(b, end).as_str())
}

/// The index just past a local number that starts at `i`, if there is one.
fn local_number(b: &[u8], i: usize, after_paren: bool) -> Option<usize> {
    if after_paren {
        bracketed_number(b, i)
    } else {
        dashed_number(b, i)
    }
}

/// Four digits that end the number at `j`: the index just past them.
fn last_four(b: &[u8], j: usize) -> Option<usize> {
    (digits(b, j, 4) && ends_token(b, j + 4)).then_some(j + 4)
}

/// `555) 010-4477` or `555)010 4477`, the `(` just before `i`.
fn bracketed_number(b: &[u8], i: usize) -> Option<usize> {
    if !digits_then(b, i, 3, b")") {
        return None;
    }
    let j = i + 4 + usize::from(b.get(i + 4) == Some(&b' '));
    digits_then(b, j, 3, b"- ")
        .then(|| last_four(b, j + 4))
        .flatten()
}

/// `555-0142` or `555-010-4477`.
fn dashed_number(b: &[u8], i: usize) -> Option<usize> {
    if !digits_then(b, i, 3, b"-") {
        return None;
    }
    last_four(b, i + 4).or_else(|| {
        digits_then(b, i + 4, 3, b"-")
            .then(|| last_four(b, i + 8))
            .flatten()
    })
}

fn phone_char(c: u8) -> bool {
    c.is_ascii_digit() || matches!(c, b' ' | b'-' | b'.' | b'(' | b')')
}

/// A `+` and a country code, then at least nine digits among spaces, hyphens, dots and brackets.
fn international(b: &[u8], i: usize) -> bool {
    let start = i + 1;
    let len = b[start..]
        .iter()
        .take(24)
        .take_while(|c| phone_char(**c))
        .count();
    let span = &b[start..start + len];
    // the span ends at its last digit: a space or a full stop after the number is not part of it
    let Some(last) = span.iter().rposition(u8::is_ascii_digit) else {
        return false;
    };
    let e = start + last + 1;
    span[0].is_ascii_digit()
        && count_digits(span) >= 9
        && !b.get(e).is_some_and(u8::is_ascii_alphanumeric)
        && !measured_epoch(b, start, e)
}

/// Only an epoch-like run read as a measure (`+1700000000 seconds`) is not a phone number.
fn measured_epoch(b: &[u8], start: usize, e: usize) -> bool {
    epoch_like(&b[start..e]) && RANGE_AFTER.contains(&word_after(b, e).as_str())
}

/// Ten or thirteen unbroken digits starting 16 or 17 (epoch seconds or milliseconds, 2020 to 2033). A real number is
/// written with a country code of one to three digits and has separators or a different shape, and no `+1` number
/// has ten digits, so `+14155550142 seconds` and `+1 415 555 0142 seconds` stay flagged.
fn epoch_like(d: &[u8]) -> bool {
    matches!(d.len(), 10 | 13)
        && d.iter().all(u8::is_ascii_digit)
        && (d.starts_with(b"16") || d.starts_with(b"17"))
}

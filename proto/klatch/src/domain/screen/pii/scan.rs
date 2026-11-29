//! Byte and window helpers the personal data checks share. Each looks at a bounded stretch of the text.

/// Exactly `n` ASCII digits at `i`, not followed by another digit.
pub(super) fn digits(b: &[u8], i: usize, n: usize) -> bool {
    i + n <= b.len()
        && b[i..i + n].iter().all(u8::is_ascii_digit)
        && !b.get(i + n).is_some_and(u8::is_ascii_digit)
}

/// Exactly `n` digits at `i`, then one of the bytes in `seps`.
pub(super) fn digits_then(b: &[u8], i: usize, n: usize, seps: &[u8]) -> bool {
    digits(b, i, n) && b.get(i + n).is_some_and(|c| seps.contains(c))
}

/// Whether `i` is not just after a digit (a number that starts at `i` starts there).
pub(super) fn run_start(b: &[u8], i: usize) -> bool {
    i == 0 || !b[i - 1].is_ascii_digit()
}

fn joins_token(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b'-' | b'.' | b'_' | b'#' | b'/')
}

/// Whether a token starts at `i`: the byte before it is not part of a word, a path or an id.
pub(super) fn starts_token(b: &[u8], i: usize) -> bool {
    i == 0 || !joins_token(b[i - 1])
}

/// Whether a token ends before `i`: the byte at `i` (if any) does not continue a word.
pub(super) fn ends_token(b: &[u8], i: usize) -> bool {
    !b.get(i)
        .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'-' || *c == b'_')
}

/// Whether no letter or digit follows at `end`.
pub(super) fn ends_word(b: &[u8], end: usize) -> bool {
    !b.get(end).is_some_and(u8::is_ascii_alphanumeric)
}

/// The `n` bytes after `at`, cut back to a character boundary.
pub(super) fn window(s: &str, at: usize, n: usize) -> &str {
    let mut end = s.len().min(at + n);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[at..end]
}

pub(super) fn count_digits(b: &[u8]) -> usize {
    b.iter().filter(|c| c.is_ascii_digit()).count()
}

pub(super) fn digit_count(s: &str) -> usize {
    count_digits(s.as_bytes())
}

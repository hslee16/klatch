//! A date written next to a birth label: `1990-06-17`, `17/06/1990`, `17.06.1990`, `June 17, 1990`.

use super::super::folding::unmarked;
use super::scan::{digits, run_start};

/// Stored lower case and without accents (`folding::unmarked`).
const MONTHS: &[&str] = &[
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec", "janv",
    "fevr", "enero", "marz", "juni", "juli",
];

fn sep(b: &[u8], i: usize) -> bool {
    matches!(b.get(i), Some(b'-' | b'/' | b'.'))
}

/// The length of a one or two digit number that starts at `i` and is followed by a separator.
fn short(b: &[u8], i: usize) -> Option<usize> {
    (1..=2).find(|n| digits(b, i, *n) && sep(b, i + n))
}

/// Four digits starting 19 or 20 at `i`.
fn year(b: &[u8], i: usize) -> bool {
    digits(b, i, 4) && matches!(&b[i..i + 2], b"19" | b"20")
}

/// `1990-06-17`: a year, a separator, then a one or two digit number.
fn year_first(b: &[u8], i: usize) -> bool {
    year(b, i) && sep(b, i + 4) && (1..=2).any(|n| digits(b, i + 5, n))
}

/// `17/06/1990`: two short numbers, each followed by a separator, then a year.
fn year_last(b: &[u8], i: usize) -> bool {
    short(b, i)
        .and_then(|n| short(b, i + n + 1).map(|m| i + n + m + 2))
        .is_some_and(|y| year(b, y))
}

/// A day-month-year or year-month-day date, or a year and a month name.
pub(super) fn has_date(w: &str) -> bool {
    let b = w.as_bytes();
    let numeric = (0..b.len()).any(|i| run_start(b, i) && (year_first(b, i) || year_last(b, i)));
    let has_year = || (0..b.len()).any(|i| run_start(b, i) && year(b, i));
    numeric || (has_year() && names_month(w))
}

fn names_month(w: &str) -> bool {
    let read = unmarked(w);
    MONTHS.iter().any(|m| read.contains(m))
}

#[cfg(test)]
pub(in super::super) fn month_names() -> &'static [&'static str] {
    MONTHS
}

//! A card number: an issuer prefix (Visa, Mastercard, Amex, Discover, Diners, JCB, UnionPay), digits in one run or in
//! a card grouping (4-4-4-4, 4-4-4-4-3, 4-6-5, 4-6-4) joined by single spaces or hyphens, not all one digit, and a
//! passing Luhn check. A long id or a list of small numbers is not one.

pub(super) fn card(b: &[u8]) -> bool {
    (0..b.len()).any(|i| card_at(b, i))
}

/// Whether a digit at `i` starts a number: not inside a word or after a hyphen.
fn card_start(b: &[u8], i: usize) -> bool {
    b[i].is_ascii_digit() && !(i > 0 && (b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'-'))
}

/// A single space or hyphen at `j` with a digit after it.
fn joined_digit(b: &[u8], j: usize) -> bool {
    matches!(b.get(j), Some(b' ' | b'-')) && b.get(j + 1).is_some_and(u8::is_ascii_digit)
}

/// The digit groups read from `i`: their lengths, the digits (at most 20), and the index just past the last group.
struct Run {
    groups: Vec<usize>,
    ds: Vec<u8>,
    end: usize,
}

impl Run {
    fn read(b: &[u8], i: usize) -> Run {
        let mut run = Run {
            groups: Vec::new(),
            ds: Vec::with_capacity(19),
            end: i,
        };
        loop {
            run.group(b);
            if run.groups.len() >= 6 || !joined_digit(b, run.end) {
                return run;
            }
            run.end += 1;
        }
    }

    /// Read the digits at `end` (until the 20-digit cap) as one group.
    fn group(&mut self, b: &[u8]) {
        let s = self.end;
        while let Some(d) = self.next_digit(b) {
            self.ds.push(d);
            self.end += 1;
        }
        self.groups.push(self.end - s);
    }

    /// The digit at `end`, while fewer than 20 have been read.
    fn next_digit(&self, b: &[u8]) -> Option<u8> {
        b.get(self.end)
            .filter(|c| c.is_ascii_digit() && self.ds.len() < 20)
            .map(|c| c - b'0')
    }

    /// One run of 13 to 19 digits, or a card grouping that stands alone.
    fn shaped(&self, alone: bool) -> bool {
        match self.groups.as_slice() {
            [n] => (13..=19).contains(n),
            g => alone && matches!(g, [4, 4, 4, 4] | [4, 4, 4, 4, 3] | [4, 6, 5] | [4, 6, 4]),
        }
    }
}

/// A card grouping stands alone: a run of four-digit values inside a longer list of numbers is data.
fn alone(b: &[u8], i: usize, j: usize) -> bool {
    let after_group = i >= 2 && matches!(b[i - 1], b' ' | b'-') && b[i - 2].is_ascii_digit();
    !after_group && !joined_digit(b, j)
}

fn card_at(b: &[u8], i: usize) -> bool {
    if !card_start(b, i) {
        return false;
    }
    let run = Run::read(b, i);
    let ds = &run.ds;
    run.shaped(alone(b, i, run.end))
        && !b.get(run.end).is_some_and(u8::is_ascii_alphanumeric)
        && ds.iter().any(|d| *d != ds[0])
        && issuer(ds)
        && luhn(ds)
}

/// The number the first `k` digits make.
fn prefix(ds: &[u8], k: usize) -> u32 {
    ds[..k].iter().fold(0u32, |a, d| a * 10 + u32::from(*d))
}

fn visa(ds: &[u8], n: usize) -> bool {
    prefix(ds, 1) == 4 && matches!(n, 13 | 16 | 19)
}

fn mastercard(ds: &[u8], n: usize) -> bool {
    ((51..=55).contains(&prefix(ds, 2)) || (2221..=2720).contains(&prefix(ds, 4))) && n == 16
}

fn amex(ds: &[u8], n: usize) -> bool {
    matches!(prefix(ds, 2), 34 | 37) && n == 15
}

/// Discover and UnionPay.
fn discover(ds: &[u8], n: usize) -> bool {
    let p2 = prefix(ds, 2);
    (prefix(ds, 4) == 6011 || p2 == 65 || (644..=649).contains(&prefix(ds, 3)) || p2 == 62)
        && (16..=19).contains(&n)
}

fn jcb(ds: &[u8], n: usize) -> bool {
    (3528..=3589).contains(&prefix(ds, 4)) && (16..=19).contains(&n)
}

fn diners(ds: &[u8], n: usize) -> bool {
    ((300..=305).contains(&prefix(ds, 3)) || matches!(prefix(ds, 2), 36 | 38))
        && (14..=19).contains(&n)
}

const ISSUERS: &[fn(&[u8], usize) -> bool] = &[visa, mastercard, amex, discover, jcb, diners];

/// Whether the leading digits are in a card issuer's range for a number of this length.
fn issuer(ds: &[u8]) -> bool {
    ISSUERS.iter().any(|f| f(ds, ds.len()))
}

/// The Luhn value of the digit `d` at position `i` from the right: every second digit doubled, less 9 past 9.
fn luhn_value(i: usize, d: u8) -> u32 {
    let d = u32::from(d);
    if i.is_multiple_of(2) {
        return d;
    }
    let x = d * 2;
    if x > 9 { x - 9 } else { x }
}

pub(in crate::domain::screen) fn luhn(ds: &[u8]) -> bool {
    let sum: u32 = ds
        .iter()
        .rev()
        .enumerate()
        .map(|(i, d)| luhn_value(i, *d))
        .sum();
    sum.is_multiple_of(10)
}

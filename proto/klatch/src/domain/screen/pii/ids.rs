//! Labelled identifiers (a government, bank or card number next to its label, a date of birth, a driving licence),
//! a bare US social security number, and an IBAN.

use super::date::has_date;
use super::scan::{digit_count, digits, ends_token, ends_word, starts_token, window};

const ID_LABELS: &[&str] = &[
    "ssn",
    "social security",
    "national id",
    "national_id",
    "passport",
    "driver's licen",
    "drivers licen",
    "driving licen",
    "tax id",
    "taxpayer id",
    "iban",
    "routing number",
    "account number",
    "account ending",
    "card ending",
    "card number",
    "card no",
];
const BIRTH_LABELS: &[&str] = &[
    "date of birth",
    "date_of_birth",
    "dob",
    "born",
    "birthday",
    "geburtsdatum",
];

fn label_before_ok(norm: &str, at: usize) -> bool {
    at == 0 || !norm.as_bytes()[at - 1].is_ascii_alphanumeric()
}

fn four_digits(w: &str) -> bool {
    digit_count(w) >= 4
}

/// A label from `labels` with a value after it that `ok` accepts (in the 28 bytes after the label).
fn labelled(norm: &str, labels: &[&str], ok: fn(&str) -> bool) -> bool {
    labels.iter().any(|l| {
        norm.match_indices(l).any(|(at, m)| {
            let end = at + m.len();
            // a short label (`dl`, `ssn`) must be a word of its own
            let whole = l.len() > 4 || ends_word(norm.as_bytes(), end);
            label_before_ok(norm, at) && whole && ok(window(norm, end, 28))
        })
    })
}

/// A government or bank identifier next to its label, a driving licence, or a date of birth.
pub(super) fn labelled_identifier(norm: &str) -> bool {
    labelled(norm, ID_LABELS, four_digits)
        || dl_value(norm)
        || labelled(norm, BIRTH_LABELS, has_date)
}

/// Eight or more characters, six digits or more and a letter, letters, digits and hyphens only.
fn licence_shaped(v: &str) -> bool {
    v.len() >= 8
        && digit_count(v) >= 6
        && v.bytes().any(|c| c.is_ascii_alphabetic())
        && v.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
}

/// `DL K204-1187-5532`: the word `dl` on its own, then a licence-shaped value (eight or more characters, six digits
/// or more and a letter). `dl speed 1234 kb/s` is not one.
fn dl_value(norm: &str) -> bool {
    norm.match_indices("dl").any(|(at, m)| {
        let end = at + m.len();
        label_before_ok(norm, at)
            && ends_word(norm.as_bytes(), end)
            && window(norm, end, 24)
                .trim_start_matches([' ', ':', '#', '=', '.', '('])
                .split([' ', ',', ')', ';'])
                .next()
                .is_some_and(licence_shaped)
    })
}

/// `123-45-6789` standing as a token of its own.
pub(super) fn ssn(b: &[u8]) -> bool {
    (0..b.len()).any(|i| {
        starts_token(b, i)
            && digits(b, i, 3)
            && b.get(i + 3) == Some(&b'-')
            && digits(b, i + 4, 2)
            && b.get(i + 6) == Some(&b'-')
            && digits(b, i + 7, 4)
            && ends_token(b, i + 11)
    })
}

/// Length of an IBAN by country code (the registry's list).
const IBAN_LENGTHS: &str = "AD24 AE23 AL28 AT20 AZ28 BA20 BE16 BG22 BH22 BR29 BY28 CH21 CR22 CY28 CZ24 DE22 DK18 DO28 \
EE20 EG29 ES24 FI18 FO18 FR27 GB22 GE22 GI23 GL18 GR27 GT28 HR21 HU28 IE22 IL23 IQ23 IS26 IT27 JO30 KW30 KZ20 LB28 \
LC32 LI21 LT20 LU20 LV21 LY25 MC27 MD24 ME22 MK19 MR27 MT31 MU30 NL18 NO15 PK24 PL28 PS29 PT25 QA29 RO24 RS22 SA24 \
SC31 SE24 SI19 SK24 SM27 ST25 SV28 TL23 TN24 TR26 UA29 VA22 VG24 XK20";

/// Capitals then two digits, then capitals and digits only, with at least ten digits.
fn iban_shaped(b: &[u8]) -> bool {
    b.len() >= 15
        && b[..2].iter().all(u8::is_ascii_uppercase)
        && b[2..4].iter().all(u8::is_ascii_digit)
        && b[4..]
            .iter()
            .all(|c| c.is_ascii_digit() || c.is_ascii_uppercase())
        && b.iter().filter(|c| c.is_ascii_digit()).count() >= 10
}

/// Whether `t` has the length its country's IBAN uses.
fn registered_length(t: &str) -> bool {
    IBAN_LENGTHS
        .split_whitespace()
        .any(|e| e.starts_with(&t[..2]) && e[2..].parse() == Ok(t.len()))
}

/// An IBAN: a registered country code, two digits, and the length that country uses, capitals and digits only, with at
/// least ten digits. A hash in capitals (`BA12C4E5...`) has the wrong length for its country.
pub(super) fn iban(fold: &str) -> bool {
    fold.split(|c: char| !c.is_ascii_alphanumeric())
        .any(|t| iban_shaped(t.as_bytes()) && registered_length(t))
}

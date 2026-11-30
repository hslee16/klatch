//! The matching copy of a text: what the screen and the scrub floor compare against, never what is stored or delivered.

use std::borrow::Cow;

use super::super::credentials::strip_invisible;
use super::super::invisible::is_blank;
use super::{letterforms, marks};

/// The text without invisible characters or combining marks, with full-width forms, the letter forms NFKC maps to
/// ASCII and the decimal digits of every script folded (`letterforms`, `digits`), a lookalike Cyrillic, Greek or
/// Armenian letter inside a word that also has Latin letters (after those folds) mapped to the Latin one, and white space
/// collapsed to single spaces. Case is kept.
pub(super) fn fold(text: &str) -> String {
    fold_with(text, false, false)
}

/// `fold` then Unicode lower-casing (so `CAFE` with an accent matches `cafe` with one), then the combining marks that
/// lower-casing itself can add (the Turkish capital I with dot becomes `i` and U+0307) dropped again.
pub(super) fn fold_lower(text: &str) -> String {
    lowered(fold(text))
}

/// The skeleton: every lookalike letter mapped in every word, so a term in another script is found when a few of its
/// letters were swapped for Latin ones (the swapped word has Latin letters, so `fold` alone would map the rest to Latin).
pub(super) fn skeleton(text: &str) -> String {
    lowered(fold_with(text, true, false))
}

/// `fold_lower` with the blank-rendering separators read as a space instead of dropped (#1827).
pub(super) fn spaced_lower(text: &str) -> String {
    lowered(fold_with(text, false, true))
}

fn lowered(folded: String) -> String {
    folded
        .to_lowercase()
        .chars()
        .filter(|c| !marks::is_combining(*c))
        .collect()
}

/// `fold`, with the lookalike letters mapped in every word (`all`) or only in a word that has a Latin letter, and the
/// blank-rendering separators (`invisible::is_blank`) read as a space (`blank_space`) instead of dropped.
fn fold_with(text: &str, all: bool, blank_space: bool) -> String {
    let clean = strip_invisible(&blanks_read_as_spaces(text, blank_space));
    let mut out = String::with_capacity(clean.len());
    let mut word = String::new();
    for w in clean.split_whitespace() {
        straighten(w, &mut word);
        push_word(&mut out, &word, all);
    }
    out
}

/// The text with every blank-rendering separator as a space when `blank_space`, else the text as it is.
fn blanks_read_as_spaces(text: &str, blank_space: bool) -> Cow<'_, str> {
    if !blank_space {
        return Cow::Borrowed(text);
    }
    Cow::Owned(
        text.chars()
            .map(|c| if is_blank(c) { ' ' } else { c })
            .collect(),
    )
}

/// One word without combining marks or blanks, its letter forms and digits folded, written into `word`.
fn straighten(w: &str, word: &mut String) {
    word.clear();
    word.extend(w.chars().filter(kept).map(letterforms::straight));
}

fn kept(c: &char) -> bool {
    !marks::is_combining(*c) && !is_blank(*c)
}

/// Append a non-empty `word` to `out` after a single space, its lookalike letters mapped when `all` or when it has a
/// Latin letter.
fn push_word(out: &mut String, word: &str, all: bool) {
    if word.is_empty() {
        return;
    }
    if !out.is_empty() {
        out.push(' ');
    }
    let latin = all || word.chars().any(|c| c.is_ascii_alphabetic());
    out.extend(word.chars().map(|c| if latin { lookalike(c) } else { c }));
}

fn lookalike(c: char) -> char {
    match c {
        'а' | 'А' | 'α' | 'Α' => 'a',
        'в' | 'В' | 'β' | 'Β' => 'b',
        'с' | 'С' | 'ϲ' => 'c',
        'ԁ' | 'Ԁ' => 'd',
        'е' | 'Е' | 'ε' | 'Ε' => 'e',
        'ԛ' | 'Ԛ' => 'q',
        'ԝ' | 'Ԝ' => 'w',
        'ɡ' => 'g',
        'һ' | 'Н' | 'Η' => 'h',
        'і' | 'І' | 'ı' | 'ι' | 'Ι' => 'i',
        'ј' | 'Ј' => 'j',
        'к' | 'К' | 'κ' | 'Κ' => 'k',
        'ӏ' | 'Ӏ' => 'l',
        'м' | 'М' | 'Μ' => 'm',
        'ո' | 'η' | 'Ν' => 'n',
        'о' | 'О' | 'ο' | 'Ο' | 'օ' | 'Օ' => 'o',
        'р' | 'Р' | 'ρ' | 'Ρ' => 'p',
        'ѕ' | 'Ѕ' => 's',
        'т' | 'Т' | 'τ' | 'Τ' => 't',
        'υ' => 'u',
        'ν' => 'v',
        'х' | 'Х' | 'χ' | 'Χ' => 'x',
        'у' | 'У' | 'γ' | 'Υ' | 'Ү' | 'ү' => 'y',
        'Ζ' => 'z',
        _ => c,
    }
}

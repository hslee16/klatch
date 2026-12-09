//! The matching copy of a text: what the screen and the scrub floor compare against, never what is stored or delivered.

use std::borrow::Cow;
use std::ops::Range;

use super::super::credentials::strip_invisible;
use super::super::invisible::is_blank;
use super::{letterforms, letterforms_multi, marks};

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
    lowered(fold(&decomposed(text)))
}

/// The text in canonical decomposition (NFD, #2604), for the scrub floor's copies only: a precomposed letter becomes its
/// base and a combining mark, which `fold` then drops, so a term typed with an accent matches the text typed with the
/// accent as a separate mark and the reverse. The injection screen and the PII rules keep the precomposed letters (their
/// phrase lists and excerpts read them; `unmarked`). The text is returned as it is when it is all ASCII.
fn decomposed(text: &str) -> Cow<'_, str> {
    use unicode_normalization::UnicodeNormalization;
    if text.is_ascii() {
        return Cow::Borrowed(text);
    }
    Cow::Owned(text.nfd().collect())
}

/// The skeleton: every lookalike letter mapped in every word, so a term in another script is found when a few of its
/// letters were swapped for Latin ones (the swapped word has Latin letters, so `fold` alone would map the rest to Latin).
pub(super) fn skeleton(text: &str) -> String {
    lowered(fold_with(&decomposed(text), true, false))
}

/// `fold_lower` with the blank-rendering separators read as a space instead of dropped (#1827).
pub(super) fn spaced_lower(text: &str) -> String {
    lowered(fold_with(&decomposed(text), false, true))
}

/// Unicode lower-casing that keeps every character's place and byte length, so an offset into the copy is the same
/// offset into the text (#2353). A character whose lower case has another length (the Turkish capital I with dot) stays.
pub(super) fn lower_aligned(text: &str) -> String {
    text.chars().map(lower_in_place).collect()
}

fn lower_in_place(c: char) -> char {
    let mut lower = c.to_lowercase();
    match (lower.next(), lower.next()) {
        (Some(l), None) if l.len_utf8() == c.len_utf8() => l,
        _ => c,
    }
}

/// A lower-cased copy without the marks of the precomposed letters the rules' phrase lists use, one character for one
/// (#2353). `fold` has already dropped a mark typed as a character of its own, so both ways of typing a listed word
/// read the same. It is not a decomposition of Unicode: a letter no list uses stays as it is.
pub(super) fn unmarked(lower: &str) -> String {
    lower.chars().map(unmarked_letter).collect()
}

fn unmarked_letter(c: char) -> char {
    match c {
        'ä' => 'a',
        'ç' => 'c',
        'é' => 'e',
        'ñ' => 'n',
        'õ' => 'o',
        'ü' => 'u',
        'й' => 'и',
        'パ' => 'ハ',
        'ビ' => 'ヒ',
        'ド' => 'ト',
        _ => c,
    }
}

/// A folded text (or list entry) with every lookalike letter mapped, in every word, one character for one: the reading
/// that finds a Latin directive written wholly in another script, and a Cyrillic phrase with Latin letters swapped in
/// (#2353). The Cyrillic `н` is read as the capital is (`h`), so both cases of a listed word read the same.
pub(super) fn every_lookalike(fold: &str) -> String {
    fold.chars()
        .map(|c| match lower_in_place(lookalike(c)) {
            'н' => 'h',
            l => unmarked_letter(l),
        })
        .collect()
}

/// The byte range of `to` that holds the same characters as `range` of `from`, two copies of one text that differ only
/// character for character.
pub(super) fn same_chars(from: &str, range: Range<usize>, to: &str) -> Range<usize> {
    let first = from[..range.start].chars().count();
    let last = first + from[range].chars().count();
    let at = |n: usize| to.char_indices().nth(n).map_or(to.len(), |(i, _)| i);
    at(first)..at(last)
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
    for c in w.chars().filter(kept) {
        match letterforms_multi::compat_letters(c) {
            Some(letters) if !c.is_ascii() => word.push_str(letters),
            _ => word.push(letterforms::straight(c)),
        }
    }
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

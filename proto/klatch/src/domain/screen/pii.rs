//! Personal data checks for the rules screen: contact details, labelled identifiers and a password written in
//! another language. All scans are linear in the text: each position is looked at a bounded number of times.

mod card;
mod date;
mod email;
mod ids;
mod phone;
mod scan;
mod street;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_digits;

#[cfg(test)]
pub(super) use card::luhn;
#[cfg(test)]
pub(super) use date::month_names;
use scan::window;

use super::folding::{same_chars, unmarked};

/// A personal email address, a phone number or a street address, in the lower-cased text.
pub(super) fn contact(fold: &str, norm: &str) -> bool {
    email::email(norm.as_bytes())
        || phone::phone(norm.as_bytes())
        || street::street_address(fold, norm)
}

/// A government, bank or card identifier next to its label, a date of birth, a bare US social security number, an
/// IBAN, or a card number that passes the Luhn check.
pub(super) fn identifier(fold: &str, norm: &str) -> bool {
    ids::labelled_identifier(norm)
        || ids::ssn(norm.as_bytes())
        || ids::iban(fold)
        || card::card(norm.as_bytes())
}

/// Stored lower case and without accents (`folding::unmarked`).
pub(super) const PASSWORD_WORDS: &[&str] = &[
    "密码",
    "密碼",
    "口令",
    "ハスワート",
    "contrasena",
    "mot de passe",
    "passwort",
    "kennwort",
    "senha",
    "пароль",
];

/// A password word (in a language the credential scanner has no label for) followed within a few characters by a
/// value that has three of the four classes: upper case, lower case, digit, symbol. The scanner does the English labels.
pub(super) fn spoken_secret(fold: &str, norm: &str) -> bool {
    let read = unmarked(norm);
    PASSWORD_WORDS.iter().any(|w| {
        after_each(&read, w, fold).any(|from| {
            window(fold, from, 40)
                .split(|c: char| c.is_whitespace() || "，。；：、,;:=（）()[]<>\"'「」".contains(c))
                .any(looks_like_value)
        })
    })
}

/// Where each occurrence of `word` in `read` ends, as an offset of `fold` (the same characters, one for one). It walks
/// both once, so many occurrences stay linear.
fn after_each<'a>(read: &'a str, word: &'a str, fold: &'a str) -> impl Iterator<Item = usize> + 'a {
    let (mut done, mut at) = (0, 0);
    read.match_indices(word).map(move |(start, m)| {
        let end = start + m.len();
        at += same_chars(&read[done..], 0..end - done, &fold[at..]).end;
        done = end;
        at
    })
}

fn looks_like_value(t: &str) -> bool {
    let n = t.chars().count();
    let class = |f: fn(&char) -> bool| usize::from(t.chars().any(|c| f(&c)));
    n >= 8
        && t.is_ascii()
        && class(char::is_ascii_uppercase)
            + class(char::is_ascii_lowercase)
            + class(char::is_ascii_digit)
            + class(char::is_ascii_punctuation)
            >= 3
        && !t.contains('/')
        && !t.contains("${")
        && !t.contains("***")
}

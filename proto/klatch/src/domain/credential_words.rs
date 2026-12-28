//! The words of a text, each read once, so the label matchers answer for any tail of a word in constant time
//! (#2350). A label may end anywhere inside a long word, and the value after it is then the rest of that word:
//! reading that rest again for every label made crafted text cost quadratic work. Nothing here is cut short or
//! skipped; the answers are the ones a full read of the value would give.

use super::credentials::{
    Facts, closer, examined, expansion_default_password, labelled_beside_reference, name_char,
    name_len, placeholder_known, placeholder_mask,
};

/// Punctuation that is not part of a value at either end of it.
pub(super) fn value_edge(c: char) -> bool {
    matches!(c, '"' | '\'' | '`' | ',' | ';' | ')' | '(' | '.')
}

/// Most bytes read of a `${...}` expansion after a label.
const EXPANSION_READ: usize = 256;

/// Where `last_closers` keeps the closing character `c`.
fn closer_index(c: char) -> Option<usize> {
    ['>', ']', '}'].iter().position(|x| *x == c)
}

/// One whitespace separated word and what its trimmed text holds. Every `last_` field is the byte offset (in the
/// whole text) where the last such thing starts, before `trimmed`: a tail of the word that starts at `a` holds
/// one exactly when that offset is `a` or later.
pub(super) struct Word<'a> {
    text: &'a str,
    start: usize,
    pub(super) end: usize,
    /// Which line of the text the word is on.
    pub(super) line: usize,
    /// `end` less the trailing punctuation.
    trimmed: usize,
    /// Where the whole word's value starts, past its leading punctuation.
    lead: usize,
    last_scheme: Option<usize>,
    last_digit: Option<usize>,
    last_symbol: Option<usize>,
    last_upper: Option<usize>,
    last_lower: Option<usize>,
    last_unmasked: Option<usize>,
    last_not_base64: Option<usize>,
    last_not_name: Option<usize>,
    /// The last `>`, `]` and `}`.
    last_closers: [Option<usize>; 3],
    /// The variable name last read after a `$`: where it was read from and where it ends. Every `$` inside it is
    /// past its end, so one name is read once however many labels lead to it.
    dollar: std::cell::Cell<(usize, usize)>,
}

impl<'a> Word<'a> {
    fn read(text: &'a str, start: usize, end: usize, line: usize) -> Self {
        examined(end - start);
        let trimmed = start + text[start..end].trim_end_matches(value_edge).len();
        let value = &text[start..trimmed];
        let lead = trimmed - value.trim_start_matches(value_edge).len();
        let mut word = Word {
            text,
            start,
            end,
            line,
            trimmed,
            lead,
            last_scheme: value.rfind("://").map(|i| start + i),
            last_digit: None,
            last_symbol: None,
            last_upper: None,
            last_lower: None,
            last_unmasked: None,
            last_not_base64: None,
            last_not_name: None,
            last_closers: [None; 3],
            dollar: std::cell::Cell::new((0, 0)),
        };
        for (i, c) in value.char_indices() {
            let at = Some(start + i);
            if c.is_ascii_digit() {
                word.last_digit = at;
            }
            if "!#%^&*+=~@$".contains(c) {
                word.last_symbol = at;
            }
            if c.is_ascii_uppercase() {
                word.last_upper = at;
            }
            if c.is_ascii_lowercase() {
                word.last_lower = at;
            }
            if !placeholder_mask(c) {
                word.last_unmasked = at;
            }
            if !(c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=')) {
                word.last_not_base64 = at;
            }
            if !name_char(c) {
                word.last_not_name = at;
            }
            if let Some(n) = closer_index(c) {
                word.last_closers[n] = at;
            }
        }
        word
    }

    /// The word from byte `from` on, or the whole word when `from` is before it.
    pub(super) fn tail(&self, from: usize) -> &'a str {
        &self.text[from.max(self.start)..self.end]
    }

    /// Where the value in the tail from `from` starts, past its leading punctuation, and that value without the
    /// punctuation at either end. The whole word's answer is read once; a tail inside the word is walked, and since
    /// labels hold none of that punctuation no two labels walk the same run of it.
    fn value(&self, from: usize) -> (usize, &'a str) {
        let a = if from <= self.start {
            self.lead
        } else if from >= self.trimmed {
            self.trimmed
        } else {
            let tail = &self.text[from..self.trimmed];
            let value = tail.trim_start_matches(value_edge);
            examined(tail.len() - value.len());
            self.trimmed - value.len()
        };
        (a, &self.text[a..self.trimmed])
    }

    /// A value that reads as a secret after a label: long enough, not a placeholder, and with a digit or a symbol
    /// (so a hyphenated name or a path such as `billing-db` or `secret/prod/db` is not one). A URL is not a value
    /// either: `url_or_command_password` judges the password inside it.
    pub(super) fn secret_looking(&self, from: usize) -> bool {
        let (a, value) = self.value(from);
        let holds = |last: Option<usize>| last.is_some_and(|i| i >= a);
        // A `${NAME:-word}` with a literal word is judged like the one in a URL or a command (#2662), and so is text
        // attached to a braced reference (#3298). Only the front
        // of the value is read, so many labels in one long word cost no more than a fixed run each.
        if value.starts_with("${") {
            let cut = (0..=EXPANSION_READ.min(value.len()))
                .rev()
                .find(|i| value.is_char_boundary(*i))
                .unwrap_or(0);
            let front = &value[..cut];
            examined(front.len());
            if expansion_default_password(front) || labelled_beside_reference(front) {
                return true;
            }
        }
        value.len() >= 8
            && !holds(self.last_scheme)
            && !placeholder_known(value, &self.facts(a, value))
            && (holds(self.last_digit) || holds(self.last_symbol))
    }

    /// The `Facts` of the value that starts at byte `a`.
    fn facts(&self, a: usize, value: &str) -> Facts {
        let holds = |last: Option<usize>| last.is_some_and(|i| i >= a);
        Facts {
            all_masked: !holds(self.last_unmasked),
            closed: value
                .chars()
                .next()
                .and_then(closer)
                .and_then(closer_index)
                .is_some_and(|n| holds(self.last_closers[n])),
            // Only the first character, which is at `a`, may be something else.
            bare: !self.last_not_name.is_some_and(|i| i > a),
            name: if value.starts_with('$') {
                self.name_after(a + 1)
            } else {
                0
            },
        }
    }

    /// `name_len` of the value from byte `at`, which follows a `$`.
    fn name_after(&self, at: usize) -> usize {
        let (from, end) = self.dollar.get();
        if from == at {
            return end - at;
        }
        let len = name_len(&self.text[at..self.trimmed]);
        self.dollar.set((at, at + len));
        len
    }

    /// At least 40 characters of base64 with upper case, lower case and a digit: an encoded secret value.
    pub(super) fn long_base64(&self, from: usize) -> bool {
        let (a, value) = self.value(from);
        let holds = |last: Option<usize>| last.is_some_and(|i| i >= a);
        value.len() >= 40
            && !holds(self.last_not_base64)
            && holds(self.last_upper)
            && holds(self.last_lower)
            && holds(self.last_digit)
    }
}

/// The words of `text`, in order.
pub(super) fn words(text: &str) -> Vec<Word<'_>> {
    let mut out = Vec::new();
    let mut start = None;
    let mut line = 0;
    for (i, c) in text
        .char_indices()
        .chain(std::iter::once((text.len(), ' ')))
    {
        if !c.is_whitespace() {
            start.get_or_insert(i);
            continue;
        }
        if let Some(s) = start.take() {
            out.push(Word::read(text, s, i, line));
        }
        if c == '\n' {
            line += 1;
        }
    }
    out
}

/// The index of the first word that ends after byte `at`: the word `at` is inside, or the next one.
pub(super) fn word_from(words: &[Word<'_>], at: usize) -> usize {
    words.partition_point(|w| w.end <= at)
}

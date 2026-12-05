//! The scrub floor's matching copy of a text (#1731), shared by the floor and the rules judge.

use std::cell::OnceCell;

use super::super::invisible::is_blank;
use super::folding::{fold_lower, skeleton, spaced_lower};

/// The scrub floor's view of one text (#1731): the lower-cased text as written, and a normalised copy for matching
/// only (invisible characters and combining marks dropped, full-width, mathematical and enclosed letter forms, the decimal
/// digits of every script (#1852) and lookalike Cyrillic, Greek or Armenian letters inside a Latin word folded to ASCII,
/// runs of white space and line breaks collapsed to one space, Unicode lower-cased). Built once per text;
/// what is stored or delivered is never changed. Both passes are linear: the copy is at most about the text's own size
/// (a post is capped at 32 KiB), there is no regex, and a term is at most 200 bytes.
pub(crate) struct FloorText {
    lower: String,
    folded: String,
    skeleton: OnceCell<String>,
    /// The text read with blank-rendering separators as spaces; built only when the text has one (#1827), else the folded
    /// copy is that reading.
    spaced: Option<String>,
}

impl FloorText {
    pub(crate) fn new(text: &str) -> Self {
        FloorText {
            lower: text.to_lowercase(),
            folded: fold_lower(text),
            skeleton: OnceCell::new(),
            spaced: text.chars().any(is_blank).then(|| spaced_lower(text)),
        }
    }

    /// Whether `term` is in the text as written (any case) or through the disguises above. The plain test is kept, so
    /// the floor refuses everything it did before, and a term written in the script the fold rewrites inside a mixed word
    /// is still found as written.
    pub(crate) fn contains(&self, term: &str) -> bool {
        self.lower.contains(&term.to_lowercase())
            || found(&self.folded, &fold_lower(term))
            || self.spaced_contains(term)
            || self.skeleton_contains(term)
            || self.all_script_contains(term)
    }

    /// A Latin term written as a whole word of lookalike Cyrillic, Greek or Armenian letters only (#1822), which `fold`
    /// leaves alone because the word has no Latin letter. Only a word that spells the term in full counts (a match
    /// inside a longer word does not), and only for a term that is itself ASCII once folded, so a Cyrillic term is
    /// never matched by Latin text. A real word of that script that spells the term in lookalikes is refused too.
    fn all_script_contains(&self, term: &str) -> bool {
        let wanted = fold_lower(term);
        wanted.is_ascii()
            && !wanted.is_empty()
            && self
                .skeleton
                .get_or_init(|| skeleton(&self.lower))
                .match_indices(&wanted)
                .any(|(at, m)| {
                    let hay = self.skeleton.get().map_or("", String::as_str);
                    !alphanumeric_before(hay, at) && !alphanumeric_after(hay, at + m.len())
                })
    }

    /// What the scrub floor refuses: `contains`, or the term written backwards as a whole word (#1821). The reversed
    /// reading applies only to a term that no ordinary word spells backwards (`reversible`); a letters-only term such as
    /// `reward` (`drawer`) is left to the rules judge, which holds it.
    pub(crate) fn refuses(&self, term: &str) -> bool {
        self.contains(term) || self.contains_reversed(term)
    }

    fn contains_reversed(&self, term: &str) -> bool {
        let folded = fold_lower(term);
        if !reversible(&folded) {
            return false;
        }
        let wanted: String = folded.chars().rev().collect();
        self.folded.match_indices(&wanted).any(|(at, m)| {
            !alphanumeric_before(&self.folded, at)
                && !alphanumeric_after(&self.folded, at + m.len())
        })
    }

    /// A filler or blank between two words reads as a separator: `Cafe<U+3164>Noir` is `Cafe Noir` (the reading that
    /// drops it, the folded view, stays for a filler inside a word).
    /// The term is read the same way, so a listed term typed with a hidden separator (`cafe<U+3164>noir`) matches plain
    /// `cafe noir` too. A text with no blank has no spaced copy of its own; its folded copy is that reading.
    fn spaced_contains(&self, term: &str) -> bool {
        let spaced = self.spaced.as_deref().unwrap_or(&self.folded);
        found(spaced, &spaced_lower(term))
    }

    /// A term with a letter that is not a lookalike (so not a Latin word in disguise) is also found by skeleton, built
    /// on first use; a term whose skeleton is all ASCII or has no letter outside ASCII is the all-script case (#1822).
    fn skeleton_contains(&self, term: &str) -> bool {
        let wanted = skeleton(term);
        has_letter_outside_ascii(&wanted)
            && self
                .skeleton
                .get_or_init(|| skeleton(&self.lower))
                .contains(&wanted)
    }
}

/// Whether a non-empty `wanted` occurs in `hay` (an empty one would match every text).
fn found(hay: &str, wanted: &str) -> bool {
    !wanted.is_empty() && hay.contains(wanted)
}

fn has_letter_outside_ascii(text: &str) -> bool {
    text.chars().any(|c| !c.is_ascii() && c.is_alphabetic())
}

/// Whether a folded term may be read backwards: at least `REVERSED_MIN_CHARS` characters, at least four letters, and a
/// digit, space or symbol, so a plain word (the reverse of which may be another word) is never one, and a hostname, an
/// identifier or a two-word name (whose reverse is not ordinary text) is.
fn reversible(folded: &str) -> bool {
    folded.chars().count() >= REVERSED_MIN_CHARS
        && folded.chars().filter(|c| c.is_alphabetic()).count() >= 4
        && folded.chars().any(|c| !c.is_alphabetic())
}

/// A reversible term has at least this many characters.
const REVERSED_MIN_CHARS: usize = 8;

fn alphanumeric_before(hay: &str, at: usize) -> bool {
    hay[..at]
        .chars()
        .next_back()
        .is_some_and(char::is_alphanumeric)
}

fn alphanumeric_after(hay: &str, at: usize) -> bool {
    hay[at..].chars().next().is_some_and(char::is_alphanumeric)
}

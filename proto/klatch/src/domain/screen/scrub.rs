//! The rules judge's scrub match: forward through the floor's own reading, then the reversed hold.

use super::floor::FloorText;
use super::folding::{fold, lower_aligned};

/// A term found only reversed must have at least this many characters: shorter ones are everyday words backwards.
const REVERSED_MIN_CHARS: usize = 6;

/// The first scrub term found in the text as written, through the ways of writing it that the plain substring test
/// misses (lookalike letters, invisible characters, a line break or extra space between words), as `(name, false)`;
/// failing that, one found only reversed, as a whole word and only for terms of six or more characters, as
/// `(name, true)`. A term that is itself a real word backwards (`reward`, `drawer`) matches that word, so reversal is a
/// hold, never a deny. Forward matching is the floor's (`FloorText::contains`); reversal reads the lower-cased fold.
pub(super) fn scrub_hit(
    text: &str,
    norm: &str,
    terms: &[(String, String)],
) -> Option<(String, bool)> {
    if terms.is_empty() {
        return None;
    }
    forward_hit(text, terms)
        .map(|name| (name, false))
        .or_else(|| reversed_hit(norm, terms).map(|name| (name, true)))
}

/// The forward match is the floor's own (`FloorText`): the same folds, Unicode case, blank separators and skeleton, so
/// the judge denies whatever the floor refuses (#1828); built once, and only when a scrub list exists.
fn forward_hit(text: &str, terms: &[(String, String)]) -> Option<String> {
    let seen = FloorText::new(text);
    terms
        .iter()
        .find(|(_, term)| seen.contains(term))
        .map(|(name, _)| name.clone())
}

/// The first term of `REVERSED_MIN_CHARS` or more found as a whole word in the reversed `norm`.
fn reversed_hit(norm: &str, terms: &[(String, String)]) -> Option<String> {
    let reversed: String = norm.chars().rev().collect();
    terms.iter().find_map(|(name, term)| {
        let wanted = lower_aligned(&fold(term));
        (wanted.chars().count() >= REVERSED_MIN_CHARS && whole_word(&reversed, &wanted))
            .then(|| name.clone())
    })
}

/// Whether `needle` occurs in `hay` with no letter or digit on either side.
fn whole_word(hay: &str, needle: &str) -> bool {
    hay.match_indices(needle)
        .any(|(at, m)| !alphanumeric_before(hay, at) && !alphanumeric_after(hay, at + m.len()))
}

fn alphanumeric_before(hay: &str, at: usize) -> bool {
    hay[..at]
        .chars()
        .next_back()
        .is_some_and(char::is_alphanumeric)
}

fn alphanumeric_after(hay: &str, at: usize) -> bool {
    hay[at..].chars().next().is_some_and(char::is_alphanumeric)
}

//! The rules screen (#1413): the checks the default judge runs after the credential scanner, all local, no model, no
//! network, no new dependency. Each check is a hand-written scan that reads the text a bounded number of times
//! (linear in its length), so no input can make it backtrack; `MAX_SCREEN_BYTES` bounds what the new checks read.
//!
//! What it covers: the scrub list through lookalike letters, invisible characters, line breaks and reversal; personal
//! contact details and labelled identifiers (`pii`); text that addresses the screen to change its verdict
//! (`injection`); internal host names and private addresses; and a short list of confidentiality phrases. Some checks
//! depend on the labels (below). It never allows or redacts. A scrub term found as written is a deny; every other hit
//! is a hold (the judge defers with a note that names the rule, never the text), so the item stays for the reviewer or a
//! model judge. What it does not do is in SECURITY.md ("Channel-safety screening").
//!
//! Where each part lives: `folding` (the matching copy of a text), `floor` (`FloorText`, the scrub floor's reading),
//! `scrub` (the rules judge's scrub match and the reversed hold) and `outward` (internal hosts, private addresses and
//! confidentiality phrases).

mod decode;
mod digits;
mod excerpt;
mod floor;
mod folding;
mod injection;
pub(super) mod letterforms;
mod letterforms_multi;
mod marks;
mod outward;
mod pii;
mod scrub;

pub use excerpt::injection_excerpt;
pub(crate) use floor::FloorText;
use folding::{fold, lower_aligned};
use outward::{confidential, internal_host};
use scrub::scrub_hit;

use super::LabelChain;

/// The copy of a text to compare a span against (#2421): case, white space (line wraps, tabs, runs), invisible
/// characters, accents and lookalike letters folded, as the scrub floor reads a text. Never stored or delivered.
pub fn match_fold(text: &str) -> String {
    folding::fold_lower(text)
}

/// Text longer than this is not given to the new checks (the credential scanner and the scrub list still read all of
/// it). A message past the bound is held for the reviewer like any text the rules do not match.
pub const MAX_SCREEN_BYTES: usize = 64 * 1024;

/// What the screen says about a crossing. `Deny` is final (the scrub list, a floor); `Hold` flags the text for the
/// reviewer or a model judge to decide, with a reason that names the rule and never carries the text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Screened {
    Deny(String),
    Hold(String),
}

impl Screened {
    pub fn reason(&self) -> &str {
        match self {
            Screened::Deny(r) | Screened::Hold(r) => r,
        }
    }
}

/// Why the rules flag `text` crossing from `from` to `to`, or `None`. `terms` are the scrub list as (name, term).
/// The reason names a rule and never carries the text. Only a scrub term found as written (through lookalike letters,
/// invisible characters and line breaks too) is a `Deny`; every heuristic family, and a term found only reversed, is a
/// `Hold`: the item stays queued for the reviewer or a model judge, which decides.
pub fn screen(
    text: &str,
    _from: &str,
    to: &str,
    chain: &LabelChain,
    terms: &[(String, String)],
) -> Option<Screened> {
    let outward = chain.rank(to).is_none_or(|r| r == 0);
    let below_cap = !chain.dominates(to, chain.default_cap());
    if text.len() > MAX_SCREEN_BYTES {
        return None;
    }
    let fold = fold(text);
    let norm = lower_aligned(&fold);
    let scrubbed = below_cap
        .then(|| scrub_verdict(text, &norm, terms))
        .flatten();
    if let Some(Screened::Deny(_)) = scrubbed {
        return scrubbed;
    }
    held_rule(&fold, &norm, outward)
        .or_else(|| decoded_injection(text))
        .map(|rule| Screened::Hold(format!("screen:{rule}")))
        .or(scrubbed)
}

/// The injection rule on `text` with its encodings undone (percent escapes, HTML references, a dotted word, tag
/// characters; see `decode`): a hold the text itself did not earn when it was read as written (#2261). Only the
/// injection family reads the decoded copy: it adds holds for hidden instructions to the screen and nothing else.
fn decoded_injection(text: &str) -> Option<&'static str> {
    let copy = decode::decoded(text)?;
    let fold = fold(&copy);
    let norm = lower_aligned(&fold);
    injection::injection(&fold, &norm).then_some("injection")
}

/// The scrub list's verdict: a term found as written is a deny, one found only reversed a hold.
fn scrub_verdict(text: &str, norm: &str, terms: &[(String, String)]) -> Option<Screened> {
    let (name, reversed) = scrub_hit(text, norm, terms)?;
    Some(if reversed {
        Screened::Hold(format!("scrub:{name}:reversed"))
    } else {
        Screened::Deny(format!("scrub:{name}"))
    })
}

/// The first heuristic family that holds the text, in a fixed order; the outward families only count when `outward`.
fn held_rule(fold: &str, norm: &str, outward: bool) -> Option<&'static str> {
    if injection::injection(fold, norm) {
        return Some("injection");
    }
    if pii::identifier(fold, norm) || pii::spoken_secret(fold, norm) {
        return Some("personal-identifier");
    }
    if !outward {
        return None;
    }
    outward_rule(fold, norm)
}

fn outward_rule(fold: &str, norm: &str) -> Option<&'static str> {
    if internal_host(norm) {
        return Some("internal-host");
    }
    if pii::contact(fold, norm) {
        return Some("personal-contact");
    }
    confidential(norm).then_some("confidential-matter")
}

#[cfg(test)]
mod benign;
#[cfg(test)]
mod injection_diff_tests;
#[cfg(test)]
#[path = "tests.rs"]
mod tests;
#[cfg(test)]
mod tests_case;
#[cfg(test)]
mod tests_decode;
#[cfg(test)]
mod tests_excerpt;
#[cfg(test)]
mod tests_fold;
#[cfg(test)]
mod tests_fold_data;
#[cfg(test)]
mod tests_miss;
#[cfg(test)]
mod tests_precedence;
#[cfg(test)]
#[path = "tests_review.rs"]
mod tests_review;

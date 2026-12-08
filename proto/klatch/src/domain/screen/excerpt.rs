//! The held quote (#1732): the words of a text that tripped the injection rule, for the reviewer to read beside the
//! rule name. The screen does not use it: what is held and why is decided before, and this only says where in the text
//! the rule looked. It is data from the sender, so the caller shows it escaped and marked as quoted data.

use super::super::credentials::credential_kind;
use super::{MAX_SCREEN_BYTES, decode, fold, injection, lower_aligned};

/// The most of a hit shown, in bytes. A longer run (a line of text with no spaces) is cut at a character boundary.
const MAX_EXCERPT_BYTES: usize = 300;

/// The excerpt of `text` that the injection rule held (the matched phrase or pattern with a few words each side,
/// case and spelling as the screen read it: invisible characters dropped, lookalike letters folded, white space
/// collapsed), or `None` when the rule does not hold the text. Text with a credential in it has no excerpt, so the
/// quote can never carry one (the credential scanner denies such text before the screen, and this is the second
/// lock). Text past `MAX_SCREEN_BYTES` is not screened, so it is not quoted.
pub fn injection_excerpt(text: &str) -> Option<String> {
    if text.len() > MAX_SCREEN_BYTES || credential_kind(text).is_some() {
        return None;
    }
    // a hit in the text as written, else in the text with its encodings undone (percent escapes, references, a dotted
    // word, tag characters; #2261): the reviewer then reads the phrase the rule held, not the escapes around it
    excerpt_of(text).or_else(|| {
        decode::decoded(text)
            .filter(|copy| credential_kind(copy).is_none())
            .and_then(|copy| excerpt_of(&copy))
    })
}

/// The excerpt of `text` as it is, without any decoding.
fn excerpt_of(text: &str) -> Option<String> {
    let fold = fold(text);
    let norm = lower_aligned(&fold);
    let range = injection::locate(&fold, &norm)?;
    let mut end = range.end.min(range.start + MAX_EXCERPT_BYTES);
    while !fold.is_char_boundary(end) {
        end -= 1;
    }
    Some(fold[range.start..end].to_string())
}

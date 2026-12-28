//! The `fact:` word (#3057): a post that says what was observed and how it was checked, kept apart from a
//! recommendation. klatch only writes the line; it never judges whether the claim is true or whether the check was good.

/// The body `klatch fact` posts: `fact: <what> | how: <how>`. Both parts are required and are one trimmed line each, so
/// the word and its two fields can be read back without guessing where one ends.
pub fn fact_body(what: &str, how: &str) -> Result<String, String> {
    let (what, how) = (what.trim(), how.trim());
    if what.is_empty() {
        return Err("a fact needs what you observed: put the text after the room".to_string());
    }
    if how.is_empty() {
        return Err("a fact needs how you checked it: give it with --how".to_string());
    }
    if what.contains(['\n', '\r']) || how.contains(['\n', '\r']) {
        return Err("each part of a fact is one line".to_string());
    }
    Ok(format!("{PREFIX} {what} | how: {how}"))
}

const PREFIX: &str = "fact:";

/// What a fact post saw and how it checked it (empty when it says no how).
pub fn fact_parts(body: &str) -> Option<(&str, &str)> {
    let rest = body.strip_prefix(PREFIX)?;
    let (what, how) = rest.rsplit_once(" | how:").unwrap_or((rest, ""));
    Some((what.trim(), how.trim()))
}

/// Whether a message body is a fact post.
pub fn is_fact(body: &str) -> bool {
    body.starts_with(PREFIX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fact_names_what_was_seen_and_how_it_was_checked() {
        assert_eq!(
            fact_body("the gate takes 1650 s", "read the gate log twice").as_deref(),
            Ok("fact: the gate takes 1650 s | how: read the gate log twice")
        );
    }

    #[test]
    fn both_parts_are_required() {
        assert!(fact_body("", "ran it").unwrap_err().contains("observed"));
        assert!(fact_body("it fails", "  ").unwrap_err().contains("--how"));
    }

    #[test]
    fn each_part_is_one_line() {
        assert!(fact_body("a\nb", "ran it").is_err());
        assert!(fact_body("a", "x\ny").is_err());
        assert_eq!(fact_body("  a  ", " b ").as_deref(), Ok("fact: a | how: b"));
    }

    #[test]
    fn a_fact_post_is_recognised_and_other_text_is_not() {
        assert!(is_fact("fact: a | how: b"));
        assert!(!is_fact("I recommend A"));
        assert!(!is_fact("a fact: not at the start"));
    }
}

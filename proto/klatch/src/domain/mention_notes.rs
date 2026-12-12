//! What a post says about the `@name`s in it (#2777): a name that is no member of the room (a prefix such as `@product`
//! for `product-fb` reaches no one, and a restarted session is a new name, #2771), and a member not seen for a while,
//! which is probably idle without a wake watcher and sees the post only at its next prompt. Notes, never errors: the
//! post is made either way.

use crate::domain::board::age_phrase;
use crate::domain::{MemberInfo, NEVER_SEEN, mentions, secs_between};

/// A member not seen for this long is not being polled by a live watcher (a watcher touches presence every few
/// seconds) and a working session runs a klatch command far more often.
pub const QUIET_SECS: i64 = 180;

/// The `@name`s in `body`, each once, without a trailing full stop. `@all` is left out: it is a broadcast.
fn named(body: &str) -> Vec<String> {
    let name_char = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
    let mut found: Vec<String> = Vec::new();
    for (i, _) in body.match_indices('@') {
        if body[..i].chars().next_back().is_some_and(name_char) {
            continue;
        }
        let rest = &body[i + 1..];
        let end = rest.find(|c: char| !name_char(c)).unwrap_or(rest.len());
        let name = rest[..end].trim_end_matches('.');
        if !name.is_empty() && name != "all" && !found.iter().any(|n| n == name) {
            found.push(name.to_string());
        }
    }
    found
}

/// The notes for a post by `me` with `body`, given the room's members at `now`. At most one line per name.
pub fn mention_notes(body: &str, me: &str, members: &[MemberInfo], now: i64) -> Vec<String> {
    let mut notes = Vec::new();
    for name in named(body) {
        if name == me {
            continue;
        }
        match members.iter().find(|m| m.name == name) {
            Some(m) if mentions(body, &m.name) => {
                if m.last_seen != NEVER_SEEN && secs_between(now, m.last_seen) > QUIET_SECS {
                    notes.push(format!(
                        "klatch: @{name} was last seen {} ago; if it is idle it is not watching for mail and sees this at its next prompt. For one recipient `klatch dm {name} \"<text>\"` is private; `klatch who --all` lists everyone.",
                        age_phrase(secs_between(now, m.last_seen))
                    ));
                }
            }
            Some(_) => {}
            None => {
                let like: Vec<&str> = members
                    .iter()
                    .filter(|m| {
                        m.name != me
                            && (m.name.starts_with(&format!("{name}-"))
                                || name.starts_with(&format!("{}-", m.name)))
                    })
                    .map(|m| m.name.as_str())
                    .collect();
                if like.is_empty() {
                    notes.push(format!(
                        "klatch: no member named @{name} in this room, so no one is addressed; `klatch who --all` lists the members."
                    ));
                } else {
                    notes.push(format!(
                        "klatch: no member named @{name}, so no one is addressed. Did you mean {}? A restarted session is a new name; `klatch who --all` shows the current ones.",
                        like.iter()
                            .map(|n| format!("@{n}"))
                            .collect::<Vec<_>>()
                            .join(" or ")
                    ));
                }
            }
        }
    }
    notes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(name: &str, last_seen: i64) -> MemberInfo {
        MemberInfo {
            name: name.into(),
            last_seen,
            joined: 0,
            status: None,
            status_ts: 0,
            parent: None,
            parked: None,
            kind: None,
            place: None,
            mode: None,
            advisory: false,
            evidence: Default::default(),
            harness_shown: None,
            declared_harness: None,
        }
    }

    const NOW: i64 = 10_000;

    #[test]
    fn a_prefix_of_a_live_name_says_which_member_was_meant() {
        let members = [member("product-fb", NOW - 5), member("landing-50", NOW)];
        let notes = mention_notes("@product please reply", "landing-50", &members, NOW);
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(notes[0].contains("no member named @product"), "{notes:?}");
        assert!(notes[0].contains("@product-fb"), "{notes:?}");
    }

    #[test]
    fn a_name_nobody_has_says_so_without_a_guess() {
        let members = [member("product-fb", NOW)];
        let notes = mention_notes("@nobody hi", "landing-50", &members, NOW);
        assert_eq!(notes.len(), 1);
        assert!(notes[0].contains("no member named @nobody"));
        assert!(!notes[0].contains("Did you mean"));
    }

    #[test]
    fn a_member_not_seen_for_a_while_is_said_to_see_the_post_at_its_next_prompt() {
        let members = [member("product-fb", NOW - 3600)];
        let notes = mention_notes("@product-fb are you there?", "landing-50", &members, NOW);
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(notes[0].contains("last seen 1h ago"), "{notes:?}");
        assert!(notes[0].contains("next prompt"), "{notes:?}");
    }

    #[test]
    fn a_member_seen_lately_and_the_poster_and_a_broadcast_say_nothing() {
        let members = [
            member("product-fb", NOW - 10),
            member("landing-50", NOW - 9000),
        ];
        assert!(mention_notes("@product-fb hi", "landing-50", &members, NOW).is_empty());
        assert!(mention_notes("note to self @landing-50", "landing-50", &members, NOW).is_empty());
        assert!(mention_notes("@all the build is red", "landing-50", &members, NOW).is_empty());
        assert!(mention_notes("no mention here", "landing-50", &members, NOW).is_empty());
    }

    #[test]
    fn an_address_and_a_sentence_end_are_not_a_name() {
        let members = [member("bob", NOW)];
        assert!(mention_notes("mail me at a@example.com", "x", &members, NOW).is_empty());
        assert!(mention_notes("thanks @bob.", "x", &members, NOW).is_empty());
    }

    #[test]
    fn a_name_is_noted_once_however_often_it_is_written() {
        let notes = mention_notes("@ghost and @ghost again", "x", &[], NOW);
        assert_eq!(notes.len(), 1);
    }
}

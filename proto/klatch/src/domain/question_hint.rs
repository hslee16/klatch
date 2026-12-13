//! The post-time hint (#2767): a plain `post` that reads as a question to a member or as a request for work gets one
//! line on standard error naming the command that tracks it. A pure function of the sender's own text: no model, no
//! network, nothing stored, and it posts nothing, so it cannot carry an instruction.

use crate::domain::valid_name;

/// Fewest characters of a body that is looked at.
const HINT_MIN_LEN: usize = 12;
/// At most one hint per sender per room in this many seconds.
pub const HINT_QUIET_SECS: i64 = 300;

/// What a plain post reads as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PostHint {
    /// A question addressed to a member.
    Question,
    /// A request for work.
    Work,
}

/// Words a body starts with when it already is a klatch word (or a status line), so it gets no hint.
const WORD_STARTS: [&str; 22] = [
    "seeking:",
    "question:",
    "answer to #",
    "closed #",
    "reopen #",
    "need-info #",
    "info #",
    "moved #",
    "partial #",
    "declined #",
    "failed #",
    "offering:",
    "withdrawn:",
    "status:",
    "parked:",
    "working:",
    "checkpoint:",
    "handoff:",
    "finished:",
    "pr:",
    "merged:",
    "ready:",
];
const WORK_STARTS: [&str; 5] = ["please", "can you", "could you", "need", "todo"];
/// Whether `body` names a member with `@name`.
fn addresses_a_member(body: &str) -> bool {
    body.split_whitespace().any(|w| {
        w.strip_prefix('@')
            .is_some_and(|n| valid_name(n.trim_end_matches(|c: char| !c.is_ascii_alphanumeric())))
    })
}

/// What `body` reads as, if anything: a request for work, or a question addressed with `@name`. Nothing for a body
/// that starts with a klatch word, one under 12 characters, or a plain question to nobody in particular.
pub fn classify(body: &str) -> Option<PostHint> {
    let t = body.trim();
    if t.chars().count() < HINT_MIN_LEN || WORD_STARTS.iter().any(|w| t.starts_with(w)) {
        return None;
    }
    let lower = t.to_ascii_lowercase();
    let starts = |ws: &[&str]| {
        ws.iter().any(|w| {
            lower.strip_prefix(w).is_some_and(|rest| {
                rest.chars()
                    .next()
                    .is_none_or(|c| !c.is_ascii_alphanumeric())
            })
        })
    };
    if starts(&WORK_STARTS) {
        return Some(PostHint::Work);
    }
    let questioning = lower.ends_with('?')
        || starts(&[
            "who", "what", "why", "how", "when", "where", "can", "could", "does", "is", "are",
            "should",
        ]);
    (questioning && addresses_a_member(t)).then_some(PostHint::Question)
}

/// The hint for a plain post in a room, or `None`. `dm` is whether the room is a dm; `own_recent` are the sender's
/// own earlier posts in the room as (seconds before now, body): one that would itself have drawn a hint within
/// `HINT_QUIET_SECS` silences this one, so a long chat is not nagged.
pub fn post_hint(body: &str, dm: bool, own_recent: &[(i64, &str)]) -> Option<PostHint> {
    if dm {
        return None;
    }
    let hint = classify(body)?;
    let nagged = own_recent
        .iter()
        .any(|(ago, b)| *ago < HINT_QUIET_SECS && classify(b).is_some());
    (!nagged).then_some(hint)
}

/// The line for a hint, naming the command for `room`.
pub fn hint_note(hint: PostHint, room: &str) -> String {
    match hint {
        PostHint::Question => format!(
            "klatch: this reads as a question to a member; `klatch question {room} --to MEMBER \"...\"` tracks it and shows it as unanswered after 10 minutes"
        ),
        PostHint::Work => format!(
            "klatch: this reads as a request for work; `klatch ask {room} \"<class>: ...\"` tracks it on the board"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_for_work_is_hinted_whoever_it_is_for() {
        for t in [
            "please review the parser change",
            "Can you look at the CI failure",
            "need a slug helper",
            "todo: write the docs now",
        ] {
            assert_eq!(classify(t), Some(PostHint::Work), "{t}");
        }
    }

    #[test]
    fn a_question_is_hinted_only_when_it_names_a_member() {
        assert_eq!(
            classify("@bob which index does the table use?"),
            Some(PostHint::Question)
        );
        assert_eq!(
            classify("how does @bob handle the retries"),
            Some(PostHint::Question)
        );
        assert_eq!(classify("which index does the table use?"), None);
    }

    #[test]
    fn klatch_words_short_text_and_statements_are_silent() {
        assert_eq!(classify("seeking: please review this change"), None);
        assert_eq!(classify("question: @bob which index?"), None);
        assert_eq!(classify("answer to #3: please see the docs"), None);
        assert_eq!(classify("ok?"), None);
        assert_eq!(classify("@bob the table uses a b-tree"), None);
        assert_eq!(classify("needle in a haystack here"), None);
    }

    #[test]
    fn a_dm_is_silent() {
        assert_eq!(
            post_hint("please review the parser change", true, &[]),
            None
        );
        assert!(post_hint("please review the parser change", false, &[]).is_some());
    }

    #[test]
    fn at_most_one_hint_per_five_minutes() {
        let body = "please review the parser change";
        let earlier = [(299, "need a slug helper please")];
        assert_eq!(post_hint(body, false, &earlier), None);
        let old = [(300, "need a slug helper please")];
        assert!(post_hint(body, false, &old).is_some());
        let chat = [(10, "just chatting here about nothing")];
        assert!(post_hint(body, false, &chat).is_some());
    }

    #[test]
    fn the_note_names_the_command_and_the_room() {
        assert!(hint_note(PostHint::Work, "lobby").contains("klatch ask lobby"));
        assert!(hint_note(PostHint::Question, "lobby").contains("klatch question lobby --to"));
    }
}

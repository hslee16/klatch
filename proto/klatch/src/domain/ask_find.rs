//! Finding earlier answered asks and questions (#239, #2767): `klatch find <room> <text>` lists asks in the room's history that someone
//! already answered and that look like `text`, so an asker can use the answer instead of asking again. Pure and
//! read only; it posts nothing and never decides for the asker.
//!
//! The similarity rule is deliberately plain and does not guess. An ask matches when either
//! 1. the query, lower-cased with its whitespace folded, is a substring of the ask text (same folding), or
//! 2. the ask and the query share at least `min(2, keywords in the query)` keywords, where a keyword is a
//!    run of letters and digits at least `KEYWORD_MIN_LEN` characters long, compared lower-cased.
//!
//! No stemming, no synonyms, no ranking by meaning: a match is shown with the reason (`substring` or the shared
//! words) so the asker judges it. An ask nobody answered, or one reopened after its answer, is not listed.

use crate::domain::asks::after;
use crate::domain::{
    ASK_PREFIX, CloseOutcome, Message, answer_target, body_flat, is_ask, is_question, latest_close,
    parse_question, refs_mark, reopen_target,
};
use std::collections::BTreeSet;

/// Shortest word that counts as a keyword.
pub const KEYWORD_MIN_LEN: usize = 4;

/// An earlier ask that was answered, with its latest answer and why it matched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnsweredAsk {
    pub seq: i64,
    pub sender: String,
    pub text: String,
    pub answer_seq: i64,
    pub answer_by: String,
    pub answer: String,
    /// How the asker closed the ask after that answer (#232), if they did.
    pub closed: Option<CloseOutcome>,
    /// `substring`, or the shared keywords joined by commas; `ref ` first when only the ask's refs matched (#1318).
    pub why: String,
    /// The refs the ask carried (#1318), so the asker sees what the earlier ask pointed at.
    pub refs: Vec<crate::domain::AskRef>,
    /// True for a `question:` (#2767), false for an ask.
    pub question: bool,
}

/// The answered asks in `messages` that match `query`, newest ask first. The ask text shown and matched is the
/// body after the `seeking:` prefix.
pub fn find_answered(messages: &[Message], query: &str) -> Vec<AnsweredAsk> {
    let mut out = Vec::new();
    for ask in messages
        .iter()
        .filter(|m| is_ask(&m.body) || is_question(&m.body))
    {
        let question = is_question(&ask.body);
        let latest_reopen = after(messages, ask)
            .filter(|m| m.sender == ask.sender && reopen_target(&m.body) == Some(ask.seq))
            .map(|m| m.seq)
            .max();
        let answer = after(messages, ask)
            .filter(|m| m.sender != ask.sender && answer_target(&m.body) == Some(ask.seq))
            .filter(|m| latest_reopen.is_none_or(|r| m.seq > r))
            .max_by_key(|m| m.seq);
        let Some(answer) = answer else { continue };
        let text = if question {
            parse_question(&ask.body).map_or(String::new(), |q| q.text)
        } else {
            ask.body[ASK_PREFIX.len()..].trim().to_string()
        };
        let text = text.as_str();
        let Some(why) = why_matches(query, text).or_else(|| why_refs_match(query, &ask.refs))
        else {
            continue;
        };
        let body = answer.body.as_str();
        let after = body.find(':').map_or(body, |i| &body[i + 1..]).trim();
        out.push(AnsweredAsk {
            seq: ask.seq,
            sender: ask.sender.clone(),
            text: text.to_string(),
            answer_seq: answer.seq,
            answer_by: answer.sender.clone(),
            answer: after.to_string(),
            closed: latest_close(messages, ask),
            why,
            refs: ask.refs.clone(),
            question,
        });
    }
    out.sort_by_key(|a| std::cmp::Reverse(a.seq));
    out
}

/// The line `klatch find` prints for one match: member text flattened and escaped, so it cannot pose as another line.
pub fn answered_line(a: &AnsweredAsk) -> String {
    let closed = a
        .closed
        .filter(|c| *c != CloseOutcome::Unspecified)
        .map_or(String::new(), |c| format!(" ({})", c.word()));
    let kind = if a.question { " question" } else { "" };
    format!(
        "#{}{kind} {} [{}] answered by {} (#{}){}: {}{} => {}",
        a.seq,
        a.sender,
        a.why,
        a.answer_by,
        a.answer_seq,
        closed,
        body_flat(&a.text),
        refs_mark(&a.refs),
        body_flat(&a.answer)
    )
}

fn fold(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn keywords(s: &str) -> BTreeSet<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= KEYWORD_MIN_LEN)
        .map(str::to_string)
        .collect()
}

/// Why the refs of an ask match `query` (#1318): the same rule as for the text, over every ref's kind, value, label and
/// snippet, said as `ref substring` or `ref` and the shared words. `None` when the ask has no refs or none match.
fn why_refs_match(query: &str, refs: &[crate::domain::AskRef]) -> Option<String> {
    if refs.is_empty() {
        return None;
    }
    let all = refs
        .iter()
        .map(crate::domain::AskRef::searchable)
        .collect::<Vec<_>>()
        .join(" ");
    why_matches(query, &all).map(|why| format!("ref {why}"))
}

/// Why `ask_text` matches `query`, or `None` when it does not.
fn why_matches(query: &str, ask_text: &str) -> Option<String> {
    let q = fold(query);
    if q.is_empty() {
        return None;
    }
    if fold(ask_text).contains(&q) {
        return Some("substring".into());
    }
    let wanted = keywords(query);
    if wanted.is_empty() {
        return None;
    }
    let shared: Vec<String> = wanted.intersection(&keywords(ask_text)).cloned().collect();
    (shared.len() >= wanted.len().min(2)).then(|| shared.join(","))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::Attribution;

    fn msg(seq: i64, sender: &str, body: &str) -> Message {
        Message {
            id: format!("id{seq}"),
            seq,
            sender: sender.into(),
            attribution: Attribution::Unattributed,
            label: "public".into(),
            body: body.into(),
            ts: 1000 + seq,
            kind: None,
            payload: None,
            advisory: false,
            directive: false,
            scope: None,
            refs: Vec::new(),
        }
    }

    fn room() -> Vec<Message> {
        vec![
            msg(
                1,
                "alice",
                "seeking: which port does the Gateway listen on?",
            ),
            msg(2, "bob", "answer to #1: 7878"),
            msg(3, "carol", "seeking: who owns the release pipeline"),
            msg(4, "alice", "seeking: how do I rotate the signing key"),
            msg(5, "dave", "answer to #4: klatch admin rotate-key"),
        ]
    }

    #[test]
    fn a_substring_of_an_answered_ask_matches_ignoring_case_and_spacing() {
        let found = find_answered(&room(), "  GATEWAY   listen ");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].seq, 1);
        assert_eq!(found[0].why, "substring");
        assert_eq!(found[0].answer, "7878");
        assert_eq!(found[0].answer_by, "bob");
        assert_eq!(found[0].answer_seq, 2);
    }

    #[test]
    fn two_shared_keywords_match_without_a_substring() {
        let found = find_answered(&room(), "rotate signing keys please");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].seq, 4);
        assert_eq!(found[0].why, "rotate,signing");
    }

    #[test]
    fn one_shared_keyword_is_not_enough_when_the_query_has_two() {
        assert!(find_answered(&room(), "rotate the wheels").is_empty());
    }

    #[test]
    fn a_one_keyword_query_needs_that_keyword() {
        assert_eq!(find_answered(&room(), "gateway").len(), 1);
        assert!(find_answered(&room(), "kubernetes").is_empty());
    }

    #[test]
    fn short_words_never_count_as_keywords() {
        assert!(find_answered(&room(), "do it on a").is_empty());
    }

    #[test]
    fn an_empty_query_matches_nothing() {
        assert!(find_answered(&room(), "   ").is_empty());
    }

    #[test]
    fn an_answer_posted_before_the_ask_is_not_its_answer() {
        let early = [
            msg(1, "bob", "answer to #2: guessed"),
            msg(2, "alice", "seeking: which port does the gateway use"),
        ];
        assert!(find_answered(&early, "gateway port").is_empty());
    }

    #[test]
    fn a_close_posted_before_the_ask_is_not_how_it_was_closed() {
        let m = [
            msg(1, "alice", "closed #2 ok"),
            msg(2, "alice", "seeking: which port does the gateway use"),
            msg(3, "bob", "answer to #2: 7878"),
        ];
        assert_eq!(find_answered(&m, "gateway port")[0].closed, None);
    }

    #[test]
    fn an_unanswered_ask_is_not_listed() {
        assert!(find_answered(&room(), "release pipeline").is_empty());
    }

    #[test]
    fn the_askers_own_answer_or_a_close_does_not_count_as_answered() {
        let mut m = room();
        m.push(msg(6, "carol", "answer to #3: me again"));
        m.push(msg(7, "carol", "closed #3"));
        assert!(find_answered(&m, "release pipeline").is_empty());
    }

    #[test]
    fn an_answered_ask_shows_how_the_asker_closed_it() {
        let mut m = room();
        assert_eq!(find_answered(&m, "gateway listen")[0].closed, None);
        m.push(msg(6, "alice", "closed #1 ok"));
        assert_eq!(
            find_answered(&m, "gateway listen")[0].closed,
            Some(CloseOutcome::Ok)
        );
        m.push(msg(7, "alice", "reopen #1: wrong"));
        m.push(msg(8, "erin", "answer to #1: 9000"));
        m.push(msg(9, "alice", "closed #1 unresolved"));
        assert_eq!(
            find_answered(&m, "gateway listen")[0].closed,
            Some(CloseOutcome::Unresolved)
        );
    }

    #[test]
    fn an_answered_review_ask_is_found_and_shows_only_another_members_close() {
        let mut m = vec![
            msg(1, "alice", "seeking: review: PR #7 gateway listen"),
            msg(2, "bob", "answer to #1: approved"),
            msg(3, "alice", "closed #1 ok"),
        ];
        let found = find_answered(&m, "gateway listen");
        assert_eq!((found.len(), found[0].closed), (1, None));
        m.push(msg(4, "bob", "closed #1 ok"));
        assert_eq!(
            find_answered(&m, "gateway listen")[0].closed,
            Some(CloseOutcome::Ok)
        );
    }

    #[test]
    fn a_reopened_ask_is_not_listed_until_answered_again() {
        let mut m = room();
        m.push(msg(6, "alice", "reopen #1: that port is wrong"));
        assert!(find_answered(&m, "gateway listen").is_empty());
        m.push(msg(7, "erin", "answer to #1: 9000"));
        let found = find_answered(&m, "gateway listen");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].answer, "9000");
    }

    #[test]
    fn the_latest_answer_is_shown_and_newest_ask_first() {
        let mut m = room();
        m.push(msg(6, "erin", "answer to #1: 9000"));
        m.push(msg(7, "frank", "seeking: which port does the gateway use"));
        m.push(msg(8, "bob", "answer to #7: 7878"));
        let found = find_answered(&m, "which port gateway");
        assert_eq!(found.iter().map(|a| a.seq).collect::<Vec<_>>(), vec![7, 1]);
        assert_eq!(found[1].answer, "9000");
    }

    #[test]
    fn an_answered_ask_matches_by_its_refs_when_its_text_does_not() {
        let mut ms = room();
        ms[2].refs = vec![crate::domain::AskRef {
            kind: "ci-run".into(),
            value: "nightly-4411".into(),
            label: None,
            snippet: Some("segfault in the parser".into()),
        }];
        ms.push(msg(6, "bob", "answer to #3: carol owns it"));
        let by_value = find_answered(&ms, "nightly-4411");
        assert_eq!(by_value.len(), 1);
        assert_eq!(by_value[0].seq, 3);
        assert!(by_value[0].why.starts_with("ref "), "{}", by_value[0].why);
        assert_eq!(by_value[0].refs.len(), 1);
        assert_eq!(find_answered(&ms, "segfault in the parser").len(), 1);
        assert!(find_answered(&ms, "no such thing anywhere").is_empty());
    }

    #[test]
    fn an_answered_question_is_found_by_its_text_and_marked_as_a_question() {
        let m = vec![
            msg(
                1,
                "alice",
                "question: @bob topic:ports which port does the gateway listen on?",
            ),
            msg(2, "bob", "answer to #1: 7878"),
        ];
        let found = find_answered(&m, "gateway listen");
        assert_eq!(found.len(), 1);
        assert!(found[0].question);
        assert_eq!(found[0].text, "which port does the gateway listen on?");
        assert_eq!(found[0].answer, "7878");
        assert_eq!(found[0].why, "substring");
        assert!(!find_answered(&room(), "gateway listen")[0].question);
    }

    #[test]
    fn an_unanswered_question_or_one_answered_by_its_asker_is_not_found() {
        let m = vec![
            msg(1, "alice", "question: which port does the gateway use?"),
            msg(2, "alice", "answer to #1: 7878"),
            msg(3, "alice", "question: who owns the release pipeline?"),
        ];
        assert!(find_answered(&m, "gateway").is_empty());
        assert!(find_answered(&m, "release pipeline").is_empty());
    }

    #[test]
    fn a_question_is_matched_by_its_refs_and_its_close_is_shown() {
        let mut q = msg(1, "alice", "question: is this the right fix?");
        q.refs = vec![crate::domain::AskRef {
            kind: "pr".into(),
            value: "acme/app#12".into(),
            ..Default::default()
        }];
        let m = vec![
            q,
            msg(2, "bob", "answer to #1: yes"),
            msg(3, "alice", "closed #1 ok"),
        ];
        let found = find_answered(&m, "acme/app#12");
        assert_eq!(found.len(), 1);
        assert!(found[0].why.starts_with("ref "));
        assert_eq!(found[0].closed, Some(CloseOutcome::Ok));
    }
}

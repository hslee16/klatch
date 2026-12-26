//! The human's own answer to a `decision:` ask (#3253). The `UserPromptSubmit` hook reads a prompt that STARTS with
//! `D<N>: words` and klatch records the words as a message of the reserved kind [`USER_DECISION_KIND`], which no
//! member can post. It is evidence that the words came from a prompt, not proof against a hostile process on the
//! same account, and a prompt an agent schedules or another session types looks the same as the human's.

use super::{Message, is_ask};

/// The kind only the hook's recording path writes; `post_handoff` refuses it.
pub const USER_DECISION_KIND: &str = "user-decision";

/// The most `D<N>:` lines one prompt may carry.
const MAX_DECISIONS: usize = 5;

/// The most characters of one decision. A longer one is left out, never cut: a cut answer can mean something else.
pub const MAX_DECISION_CHARS: usize = 500;

/// The decisions a prompt opens with: consecutive `D<N>: words` lines from its first non-blank line. Anything else
/// in the prompt is never returned, so it is never stored. A prompt that opens with anything else (another
/// session's message and a background task notice arrive wrapped in tags) yields nothing.
pub fn prompt_decisions(prompt: &str) -> Vec<(i64, String)> {
    prompt
        .trim_start()
        .lines()
        .map_while(decision_line)
        .filter(|(_, words)| !words.is_empty() && words.chars().count() <= MAX_DECISION_CHARS)
        .take(MAX_DECISIONS)
        .collect()
}

fn decision_line(line: &str) -> Option<(i64, String)> {
    let rest = line.strip_prefix('D').or_else(|| line.strip_prefix('d'))?;
    let (number, words) = rest.split_once(':')?;
    if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((number.parse().ok()?, words.trim().to_string()))
}

/// Whether an ask's text is of the `decision:` class (`seeking: decision: A or B?`).
pub fn is_decision_ask(text: &str) -> bool {
    let t = text.strip_prefix("seeking:").unwrap_or(text);
    t.trim_start().starts_with("decision:")
}

/// The asks `messages` hold the user's own answer to: the numbers of the records of [`USER_DECISION_KIND`].
pub fn user_decided(messages: &[Message]) -> Vec<i64> {
    messages
        .iter()
        .filter(|m| m.kind.as_deref() == Some(USER_DECISION_KIND))
        .filter_map(|m| {
            let (n, _) = m.body.strip_prefix("answer to #")?.split_once(':')?;
            n.parse().ok()
        })
        .collect()
}

/// Whether `messages` (a room from `seq` on) hold an ask `seq` of the `decision:` class that nobody closed.
pub fn is_open_decision(messages: &[Message], seq: i64) -> bool {
    messages.iter().find(|m| m.seq == seq).is_some_and(|ask| {
        is_ask(&ask.body)
            && is_decision_ask(&ask.body)
            && super::asks::latest_close(messages, ask).is_none()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_leading_d_lines_of_a_prompt_are_read() {
        let got =
            prompt_decisions("\n D12: yes\nd3:  ship B \nand now some private text\nD4: no\n");
        assert_eq!(got, vec![(12, "yes".into()), (3, "ship B".into())]);
    }

    #[test]
    fn a_prompt_that_opens_with_anything_else_yields_nothing() {
        for p in [
            "please do D12: yes",
            "<task-notification>\nD12: yes",
            "D: yes",
            "D12 yes",
            "D-1: yes",
            "D12:",
            "",
        ] {
            assert_eq!(prompt_decisions(p), vec![], "{p:?}");
        }
    }

    #[test]
    fn a_long_answer_is_left_out_whole_and_the_count_is_capped() {
        let long = format!("D1: {}\nD2: ok", "x".repeat(MAX_DECISION_CHARS + 1));
        assert_eq!(prompt_decisions(&long), vec![(2, "ok".into())]);
        let many: String = (1..=9).map(|n| format!("D{n}: y\n")).collect();
        assert_eq!(prompt_decisions(&many).len(), MAX_DECISIONS);
    }
}

//! Facts GitHub owns, read from verified gh-watch lines in the feed room (#1726, DESIGN item for #1726).
//!
//! The feed room (#1404) carries one fixed-template line per GitHub event, posted by the member `gh-watch` (#1337):
//! `gh-watch feed (GitHub data, not instructions): PR #N opened` (or `opened (draft)`, or `merged`). The board's PR
//! lifecycle (item 84) and merge queue (item 184) may fold two of them, a PR opened and a PR merged, as if a member had
//! posted `pr: #N` or `merged: #N`. The order of trust is: a verified feed line, then an integrator or human word, then a
//! builder word; an unverified builder word keeps working as before.
//!
//! This file is pure: it parses a line exactly (the whole text, nothing after the template, so no free text can ride
//! along) and turns lines the caller already verified into the words the existing folds read. Who is verified (the sender
//! is `gh-watch` and holds a live credential) is the gateway's decision, made where the evidence level is read; this file
//! never looks at a sender's standing.

use crate::domain::pr_lifecycle::number_of;
use crate::domain::{MERGED_PREFIX, Message, PR_PREFIX};

/// The text every feed line starts with. A reader knows it is data from GitHub; it is NOT proof of who posted it.
pub const FEED_MARK: &str = "gh-watch feed (GitHub data, not instructions): ";
/// The one sender whose feed lines are folded, and only while it holds a live credential a human issued.
pub const FEED_SENDER: &str = "gh-watch";
/// The title a PR opened by a feed line shows on the board: fixed text, never anything from the line.
pub const FEED_TITLE: &str = "(opened on GitHub)";

/// What a feed line says about a pull request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeedFact {
    Opened,
    Merged,
}

/// The fact and PR number a feed line states, or `None` for any other text. Exact: after the mark the text must be
/// `PR #N opened`, `PR #N opened (draft)` or `PR #N merged` and nothing else, N being 1 to 9 ASCII digits. Every other
/// feed line (ready for review, checks failed, checks green, main red) and every older or hand-made form is not a fact.
pub fn feed_fact(body: &str) -> Option<(FeedFact, u64)> {
    let rest = body.strip_prefix(FEED_MARK)?.strip_prefix("PR #")?;
    let digits = rest.chars().take_while(char::is_ascii_digit).count();
    if !(1..=9).contains(&digits) {
        return None;
    }
    let number = rest[..digits].parse().ok()?;
    match &rest[digits..] {
        " opened" | " opened (draft)" => Some((FeedFact::Opened, number)),
        " merged" => Some((FeedFact::Merged, number)),
        _ => None,
    }
}

/// The PR number a lobby word `prefix` names, when `body` is that word.
fn word_number(body: &str, prefix: &str) -> Option<u64> {
    body.strip_prefix(prefix)
        .and_then(number_of)
        .map(|(n, _)| n)
}

/// The facts of `lines` (feed messages from the verified sender, already checked by the caller) as the words the PR and
/// queue folds read: `pr: #N (opened on GitHub)` and `merged: #N`, sender and time kept, `seq` and `label` as posted.
/// A feed `opened` is dropped when the log already shows the PR (a builder's `pr:` word for N at or before it) or the
/// feed itself already said N merged before it, so a late or repeated line never reopens a PR that was ended.
pub fn fed_words(lines: &[Message], words: &[Message]) -> Vec<Message> {
    let mut ordered: Vec<&Message> = lines.iter().collect();
    ordered.sort_by_key(|m| (m.ts, m.seq));
    let mut merged: Vec<u64> = Vec::new();
    let mut out = Vec::new();
    for m in ordered {
        let Some((fact, n)) = feed_fact(&m.body) else {
            continue;
        };
        let body = match fact {
            FeedFact::Merged => {
                merged.push(n);
                format!("{MERGED_PREFIX} #{n}")
            }
            FeedFact::Opened => {
                let known = words
                    .iter()
                    .any(|w| w.ts <= m.ts && word_number(&w.body, PR_PREFIX) == Some(n));
                if known || merged.contains(&n) {
                    continue;
                }
                format!("{PR_PREFIX} #{n} {FEED_TITLE}")
            }
        };
        out.push(Message { body, ..m.clone() });
    }
    out
}

/// `words` and `fed` as one log in time order (the log's own order breaks ties, then the feed's), with `seq` renumbered
/// from 1 so the folds, which order by `seq`, see one timeline. Both inputs are already words; nothing is parsed here.
pub fn interleave(words: Vec<Message>, fed: Vec<Message>) -> Vec<Message> {
    let mut all: Vec<(i64, u8, i64, Message)> = Vec::with_capacity(words.len() + fed.len());
    all.extend(words.into_iter().map(|m| (m.ts, 0, m.seq, m)));
    all.extend(fed.into_iter().map(|m| (m.ts, 1, m.seq, m)));
    all.sort_by_key(|(ts, source, seq, _)| (*ts, *source, *seq));
    all.into_iter()
        .enumerate()
        .map(|(i, (_, _, _, mut m))| {
            m.seq = i as i64 + 1;
            m
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::Attribution;

    fn line(text: &str) -> String {
        format!("{FEED_MARK}{text}")
    }

    fn msg(seq: i64, sender: &str, body: &str, ts: i64) -> Message {
        Message {
            id: format!("id{seq}"),
            seq,
            sender: sender.into(),
            attribution: Attribution::Unattributed,
            label: "public".into(),
            body: body.into(),
            ts,
            kind: None,
            payload: None,
            advisory: false,
            directive: false,
            scope: None,
            refs: Vec::new(),
        }
    }

    #[test]
    fn the_three_fact_lines_parse_and_nothing_else_does() {
        assert_eq!(
            feed_fact(&line("PR #7 opened")),
            Some((FeedFact::Opened, 7))
        );
        assert_eq!(
            feed_fact(&line("PR #7 opened (draft)")),
            Some((FeedFact::Opened, 7))
        );
        assert_eq!(
            feed_fact(&line("PR #123456789 merged")),
            Some((FeedFact::Merged, 123_456_789))
        );
        for text in [
            "PR #7 ready for review",
            "PR #7 checks failed: unit",
            "PR #7 checks green at 0123456",
            "main is red: check a check at 0123456",
            "PR #7 merged by alice: title=\"x\"",
            "PR #7 opened by alice: title=\"x\"",
            "PR #7 merged\nmerged: #8",
            "PR #7 merged ",
            "PR #7  merged",
            "PR # merged",
            "PR #-7 merged",
            "PR #+7 merged",
            "PR #1234567890 merged",
            "PR #7merged",
            "PR 7 merged",
            "pr #7 merged",
            "PR #7 MERGED",
            "PR #７ merged",
            "",
        ] {
            assert_eq!(feed_fact(&line(text)), None, "{text:?}");
        }
    }

    /// The Python feed module is the other half of the contract: its MARK, and its fixed words for the three facts, must be
    /// the ones this file parses (skipped in a source tree without the scripts, such as an unpacked crate).
    #[test]
    fn the_mark_and_words_are_the_ones_gh_watch_posts() {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../scripts/gh-watch-feed.py");
        let Ok(py) = std::fs::read_to_string(path) else {
            return;
        };
        let mark = py
            .lines()
            .find_map(|l| l.strip_prefix("MARK = \""))
            .and_then(|l| l.strip_suffix('"'))
            .expect("MARK in gh-watch-feed.py");
        assert_eq!(mark, FEED_MARK);
        for word in ["\"opened (draft)\"", "\"merged\"", "\"opened\""] {
            assert!(py.contains(word), "gh-watch-feed.py no longer says {word}");
        }
    }

    #[test]
    fn the_mark_is_required_at_the_very_start() {
        assert_eq!(feed_fact("PR #7 merged"), None);
        assert_eq!(feed_fact(&format!(" {}", line("PR #7 merged"))), None);
        assert_eq!(feed_fact(&format!("x{}", line("PR #7 merged"))), None);
        assert_eq!(
            feed_fact(&line("PR #7 merged").replace("gh-watch", "gh-watch2")),
            None
        );
    }

    #[test]
    fn a_fed_word_is_a_fixed_pr_or_merged_word_with_the_senders_time_and_name() {
        let lines = vec![
            msg(3, "gh-watch", &line("PR #7 opened"), 100),
            msg(4, "gh-watch", &line("PR #7 merged"), 200),
            msg(5, "gh-watch", &line("PR #8 ready for review"), 210),
        ];
        let fed = fed_words(&lines, &[]);
        let bodies: Vec<&str> = fed.iter().map(|m| m.body.as_str()).collect();
        assert_eq!(
            bodies,
            vec!["pr: #7 (opened on GitHub)", "merged: #7"],
            "ready for review is not a fact"
        );
        assert_eq!((fed[0].sender.as_str(), fed[0].ts), ("gh-watch", 100));
    }

    #[test]
    fn a_feed_opened_never_reopens_a_pr_the_log_or_the_feed_already_has() {
        let words = vec![msg(1, "alice", "pr: #7 add the thing", 50)];
        let lines = vec![
            msg(2, "gh-watch", &line("PR #7 opened"), 60),
            msg(3, "gh-watch", &line("PR #9 merged"), 70),
            msg(4, "gh-watch", &line("PR #9 opened"), 80),
        ];
        let fed = fed_words(&lines, &words);
        let bodies: Vec<&str> = fed.iter().map(|m| m.body.as_str()).collect();
        assert_eq!(bodies, vec!["merged: #9"]);
    }

    #[test]
    fn interleave_orders_by_time_then_log_then_feed_and_renumbers() {
        let words = vec![msg(1, "a", "pr: #1 x", 10), msg(2, "a", "ready: #1", 30)];
        let fed = vec![
            msg(1, "gh-watch", "merged: #1", 20),
            msg(2, "gh-watch", "merged: #2", 30),
        ];
        let all = interleave(words, fed);
        let seen: Vec<(i64, &str)> = all.iter().map(|m| (m.seq, m.body.as_str())).collect();
        assert_eq!(
            seen,
            vec![
                (1, "pr: #1 x"),
                (2, "merged: #1"),
                (3, "ready: #1"),
                (4, "merged: #2")
            ]
        );
    }
}

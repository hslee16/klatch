//! The `directives` section of the board (#3063): each recent `directive:` of a coordinating role, with how many other
//! members answered it. Only explicit answers count (`ack #N`, `declined #N`); delivery and reading are not shown to
//! anyone (#2769). klatch does not enforce a directive. Who may give one comes from the sender's role, never the word.

use std::collections::{HashMap, HashSet};

use super::{BOARD_LIST_LIMIT, Board, Now, age_hm, more, section};
use crate::domain::hook::clip;
use crate::domain::{Attribution, HUMAN_CLOSER, Message, flat, secs_between};

/// What a directive starts with.
pub const DIRECTIVE_PREFIX: &str = "directive:";
/// The words that are read for the section, for a store query.
pub const DIRECTIVE_WORDS: [&str; 3] = [DIRECTIVE_PREFIX, "ack #", "declined #"];
/// How long a directive stays listed.
pub const DIRECTIVE_SHOWN_SECS: i64 = 24 * 3600;

/// Whether `m` is a directive: the prefix, from a sender in `authorised` (the coordinating roles) or from the person,
/// whose verified post under the reserved name only `klatch admin directive` writes.
pub fn is_directive(m: &Message, authorised: &HashSet<String>) -> bool {
    m.body.starts_with(DIRECTIVE_PREFIX)
        && (authorised.contains(&m.sender)
            || (m.sender == HUMAN_CLOSER && m.attribution == Attribution::Verified))
}

/// One listed directive and the answers of the other members.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Directive {
    pub seq: i64,
    pub sender: String,
    pub ts: i64,
    pub text: String,
    pub acked: usize,
    pub declined: usize,
    /// The members asked to answer: everyone listed on the board but the sender.
    pub of: usize,
}

/// The number an `ack #N` or `declined #N` answers, and whether it was declined.
fn reply(body: &str) -> Option<(i64, bool)> {
    let (rest, declined) = match body.strip_prefix("ack #") {
        Some(rest) => (rest, false),
        None => (body.strip_prefix("declined #")?, true),
    };
    let end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    Some((rest[..end].parse().ok()?, declined))
}

/// The directives among `messages` whose sender is in `authorised`, newer than `DIRECTIVE_SHOWN_SECS`, counted over
/// `members`. A member's latest answer is the one counted.
pub fn directives(
    messages: &[Message],
    authorised: &HashSet<String>,
    members: &[&str],
    now: i64,
) -> Vec<Directive> {
    messages
        .iter()
        .filter(|m| is_directive(m, authorised))
        .filter(|m| secs_between(now, m.ts) <= DIRECTIVE_SHOWN_SECS)
        .filter_map(|m| {
            let text = m.body.strip_prefix(DIRECTIVE_PREFIX)?.trim();
            let asked: HashSet<&str> = members.iter().copied().filter(|n| *n != m.sender).collect();
            let mut answers: HashMap<&str, bool> = HashMap::new();
            for r in messages.iter().filter(|r| r.seq > m.seq) {
                if let Some((n, declined)) = reply(&r.body)
                    && n == m.seq
                    && asked.contains(r.sender.as_str())
                {
                    answers.insert(&r.sender, declined);
                }
            }
            let declined = answers.values().filter(|d| **d).count();
            Some(Directive {
                seq: m.seq,
                sender: m.sender.clone(),
                ts: m.ts,
                text: text.into(),
                acked: answers.len() - declined,
                declined,
                of: asked.len(),
            })
        })
        .collect()
}

/// The `directives` section, the newest first; absent when there are none.
pub(super) fn render(board: &Board, now: Now, out: &mut String) {
    if board.directives.is_empty() {
        return;
    }
    section(out, "directives:", None);
    for d in board.directives.iter().rev().take(BOARD_LIST_LIMIT) {
        let declined = match d.declined {
            0 => String::new(),
            n => format!(", {n} declined"),
        };
        out.push_str(&format!(
            "  #{} {} {}, {} of {} acknowledged{declined}: {}\n",
            d.seq,
            flat(&d.sender),
            age_hm(now.since(d.ts)),
            d.acked,
            d.of,
            clip(&d.text)
        ));
    }
    more(out, board.directives.len(), "directives");
}

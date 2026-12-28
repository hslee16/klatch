//! The critical path of a room's asks and answers (#3061), for work that has no goal. A member waits for two things the
//! store records: an ask it then answers, and an answer to an ask of its own. Followed back from the last answer, each
//! message's predecessor is the latest such message that reached its sender before it. Only the ask and answer words are
//! read; the result names members and seconds.

use crate::domain::{answer_target, flat, is_ask};
use std::collections::{BTreeSet, HashMap};

/// One ask-word message: where it is, who sent it, when, and its first words.
#[derive(Debug, Clone, Copy)]
pub struct HandoffWord<'a> {
    pub seq: i64,
    pub sender: &'a str,
    pub ts: i64,
    pub head: &'a str,
}

/// The chain that ended last: the member that started it, then each member that carried it on and the seconds since the
/// message it waited for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HandoffChain {
    pub seconds: i64,
    pub start: String,
    pub links: Vec<(String, i64)>,
}

/// How many links the line shows, the latest ones.
const SHOWN_LINKS: usize = 12;

impl HandoffChain {
    /// The chain as one line: the seconds, the starting member, then each member and what it added.
    pub fn line(&self) -> String {
        let left_out = self.links.len().saturating_sub(SHOWN_LINKS);
        let mut parts = vec![flat(&self.start)];
        if left_out > 0 {
            parts.push(format!("{left_out} more"));
        }
        parts.extend(
            self.links[left_out..]
                .iter()
                .map(|(member, secs)| format!("{} +{secs}s", flat(member))),
        );
        format!(
            "critical path of asks and answers: {}s: {}",
            self.seconds,
            parts.join(", ")
        )
    }
}

/// The chain over `words` of one room, or `None` when nobody answered another's ask. An ask reaches the members that
/// answer it, an answer reaches the asker; the path ends at the last answer and goes back one message at a time, so it
/// ends at the first message whose sender nothing had reached yet.
pub fn handoff_chain(words: &[HandoffWord<'_>]) -> Option<HandoffChain> {
    let by_seq: HashMap<i64, &HandoffWord> = words.iter().map(|w| (w.seq, w)).collect();
    // (member reached, seq of the message that reached it)
    let mut reached: HashMap<&str, BTreeSet<i64>> = HashMap::new();
    let mut answers = BTreeSet::new();
    for w in words {
        let Some(ask) = answer_target(w.head)
            .filter(|n| *n < w.seq)
            .and_then(|n| by_seq.get(&n))
            .filter(|a| is_ask(a.head) && a.sender != w.sender)
        else {
            continue;
        };
        answers.insert(w.seq);
        reached.entry(ask.sender).or_default().insert(w.seq);
        reached.entry(w.sender).or_default().insert(ask.seq);
    }
    let end = *by_seq.get(answers.last()?)?;
    let mut at = end;
    let mut links = Vec::new();
    // each step goes to a lower seq, so the walk ends
    while let Some(before) = reached
        .get(at.sender)
        .and_then(|seqs| seqs.range(..at.seq).next_back())
        .and_then(|seq| by_seq.get(seq))
    {
        links.push((at.sender.to_string(), (at.ts - before.ts).max(0)));
        at = before;
    }
    links.reverse();
    Some(HandoffChain {
        seconds: links.iter().map(|(_, s)| s).sum(),
        start: at.sender.to_string(),
        links,
    })
}

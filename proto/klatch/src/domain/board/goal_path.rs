//! The critical path of a goal (#3061), from the timestamps of its posts: when the goal was stated, when each part was
//! added, when each part was said to be done and by whom. Read only; no message text is used, and the report names
//! parts, members and seconds. Each member's clock is not modelled: a part starts when it was added or when the part it
//! waits on was done, whichever is later, and ends when it was said to be done.

use super::goals::{GOAL_PREFIX, PART_DONE_PREFIX, number_ref, parse_part};
use crate::domain::{Message, flat};
use std::collections::BTreeMap;

/// When one part was added and, if it was said to be done, when and by whom.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartTimes {
    pub seq: i64,
    pub after: Option<i64>,
    pub posted: i64,
    pub done: Option<(i64, String)>,
    /// The seq of the `part-done` post, which orders two parts done in the same second.
    pub done_seq: i64,
}

/// The timestamps of one goal and its parts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoalTimes {
    pub seq: i64,
    pub at: i64,
    pub parts: Vec<PartTimes>,
}

/// One link of the critical path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub part: i64,
    pub member: String,
    pub seconds: i64,
}

/// What the timestamps say about a goal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathReport {
    pub goal: i64,
    /// Seconds from the goal being stated to the last part done.
    pub elapsed: i64,
    /// The chain of parts that ended last, earliest first.
    pub chain: Vec<Link>,
    /// Seconds from the second-last part done to the last, when two or more are done.
    pub serial_tail: Option<i64>,
    /// The longest single part and its seconds.
    pub longest: (i64, i64),
    /// Seconds that members who had finished their parts waited for the last part to be done, summed over members.
    pub idle: i64,
}

/// The timestamps of every goal in `messages`. A part of a goal nobody stated is left out; the first `part-done` for a
/// part is the one that counts.
pub fn goal_times(messages: &[Message]) -> Vec<GoalTimes> {
    let mut ordered: Vec<&Message> = messages.iter().collect();
    ordered.sort_by_key(|m| m.seq);
    let mut goals: Vec<GoalTimes> = ordered
        .iter()
        .filter(|m| m.body.starts_with(GOAL_PREFIX))
        .map(|m| GoalTimes {
            seq: m.seq,
            at: m.ts,
            parts: Vec::new(),
        })
        .collect();
    for m in &ordered {
        if let Some((goal, after, _)) = parse_part(&m.body)
            && let Some(g) = goals.iter_mut().find(|g| g.seq == goal)
        {
            g.parts.push(PartTimes {
                seq: m.seq,
                after,
                posted: m.ts,
                done: None,
                done_seq: 0,
            });
        } else if let Some((part, _)) = m.body.strip_prefix(PART_DONE_PREFIX).and_then(number_ref) {
            for p in goals.iter_mut().flat_map(|g| g.parts.iter_mut()) {
                if p.seq == part && p.done.is_none() {
                    p.done = Some((m.ts, m.sender.clone()));
                    p.done_seq = m.seq;
                }
            }
        }
    }
    goals
}

/// When `part` could start: it was added, and the part it waits on was done.
fn started(goal: &GoalTimes, part: &PartTimes) -> i64 {
    let waited = part
        .after
        .and_then(|a| goal.parts.iter().find(|p| p.seq == a))
        .and_then(|p| p.done.as_ref())
        .map_or(part.posted, |(ts, _)| *ts);
    part.posted.max(waited)
}

/// The critical path of `goal`, or `None` when no part is done yet.
pub fn critical_path(goal: &GoalTimes) -> Option<PathReport> {
    let mut done: Vec<(&PartTimes, i64)> = goal
        .parts
        .iter()
        .filter_map(|p| p.done.as_ref().map(|(ts, _)| (p, *ts)))
        .collect();
    done.sort_by_key(|&(p, ts)| (ts, p.done_seq));
    let &(last, last_ts) = done.last()?;
    let mut chain = Vec::new();
    let mut at = Some(last);
    while let Some(p) = at {
        let Some((ts, who)) = p.done.as_ref() else {
            break;
        };
        chain.push(Link {
            part: p.seq,
            member: who.clone(),
            seconds: ts - started(goal, p),
        });
        at = p
            .after
            .and_then(|a| goal.parts.iter().find(|q| q.seq == a))
            .filter(|_| chain.len() <= goal.parts.len());
    }
    chain.reverse();
    let longest = done
        .iter()
        .map(|&(p, ts)| (p.seq, ts - started(goal, p)))
        .max_by_key(|&(seq, secs)| (secs, std::cmp::Reverse(seq)))?;
    // done is in the order of finishing, so a member's last entry wins
    let finished: BTreeMap<&str, i64> = done
        .iter()
        .filter_map(|&(p, ts)| p.done.as_ref().map(|(_, who)| (who.as_str(), ts)))
        .collect();
    Some(PathReport {
        goal: goal.seq,
        elapsed: last_ts - goal.at,
        chain,
        serial_tail: done.len().checked_sub(2).map(|i| last_ts - done[i].1),
        longest,
        idle: finished.values().map(|ts| last_ts - ts).sum(),
    })
}

/// The report as lines of text.
pub fn render_path(report: &PathReport) -> String {
    let mut out = format!(
        "goal #{}: {} s from the goal to the last part done\n",
        report.goal, report.elapsed
    );
    let links: Vec<String> = report
        .chain
        .iter()
        .map(|l| format!("#{} by {} ({} s)", l.part, flat(&l.member), l.seconds))
        .collect();
    out.push_str(&format!("critical path: {}\n", links.join(", ")));
    if let Some(tail) = report.serial_tail {
        out.push_str(&format!(
            "serial tail: {tail} s from the second-last part done to the last\n"
        ));
    }
    let (part, secs) = report.longest;
    if report.elapsed > 0 {
        let share = (secs * 100 + report.elapsed / 2) / report.elapsed;
        out.push_str(&format!(
            "longest part: #{part}, {share}% of the {} s\n",
            report.elapsed
        ));
    } else {
        out.push_str(&format!("longest part: #{part}, {secs} s\n"));
    }
    out.push_str(&format!(
        "idle member-seconds: {} (members who had finished, waiting for the last part)\n",
        report.idle
    ));
    out
}

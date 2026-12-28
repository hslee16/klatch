//! The shared goal (#3054, option B of #3053): a `goal:` post, its `part:` posts and a `part-done:` post, folded from
//! the room's messages into a list that the board shows. Record only: klatch does not assign a part, pick the next
//! one, check that a part is really finished or close a goal. A part is held by an ordinary claim on `part:<N>`.
//! Everything a member typed is data and is escaped where it is shown.

use super::{BOARD_LIST_LIMIT, Board, Now, more, section};
use crate::domain::{Claim, Message, flat, safe_clip};

/// A message whose body starts with this text states a goal.
pub const GOAL_PREFIX: &str = "goal:";
/// A message starting with this text adds a part to a goal: `part: #<goal> [after #<part>] <text>`.
pub const PART_PREFIX: &str = "part:";
/// A message starting with this text records that a part is done: `part-done: #<part>`.
pub const PART_DONE_PREFIX: &str = "part-done:";

/// Where a part stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PartState {
    Open,
    /// A live claim on `part:<N>` is held by this member.
    Held(String),
    Done,
    /// Waits on this earlier part, which is not done.
    Blocked(i64),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub seq: i64,
    pub text: String,
    pub after: Option<i64>,
    pub state: PartState,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Goal {
    pub seq: i64,
    pub text: String,
    pub parts: Vec<Part>,
}

/// One line of text: trimmed, `None` when it is empty or has a line break (`Err(true)` is the empty case).
fn one_line(text: &str) -> Result<String, bool> {
    let t = text.trim();
    if t.is_empty() {
        return Err(true);
    }
    if t.contains(['\n', '\r']) {
        return Err(false);
    }
    Ok(t.to_string())
}

fn goal_text(text: &str) -> Result<String, String> {
    one_line(text).map_err(|empty| match empty {
        true => "a goal needs some text".to_string(),
        false => "the text of a goal is one line".to_string(),
    })
}

fn part_text(text: &str) -> Result<String, String> {
    one_line(text).map_err(|empty| match empty {
        true => "a part needs some text".to_string(),
        false => "the text of a part is one line".to_string(),
    })
}

/// The body `klatch goal` posts.
pub fn goal_body(text: &str) -> Result<String, String> {
    Ok(format!("{GOAL_PREFIX} {}", goal_text(text)?))
}

/// The body `klatch part` posts: `part: #<goal> [after #<part>] <text>`.
pub fn part_body(goal: i64, after: Option<i64>, text: &str) -> Result<String, String> {
    let text = part_text(text)?;
    Ok(match after {
        Some(a) => format!("{PART_PREFIX} #{goal} after #{a} {text}"),
        None => format!("{PART_PREFIX} #{goal} {text}"),
    })
}

/// The body `klatch part-done` posts.
pub fn part_done_body(part: i64) -> String {
    format!("{PART_DONE_PREFIX} #{part}")
}

/// `#<n>` at the start of `s`: the number and the rest of the text after it.
pub(super) fn number_ref(s: &str) -> Option<(i64, &str)> {
    let s = s.trim_start().strip_prefix('#')?;
    let end = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
    let n = s[..end].parse().ok()?;
    Some((n, s[end..].trim_start()))
}

/// A `part:` body read back: the goal, the part it waits on and the text.
pub(super) fn parse_part(body: &str) -> Option<(i64, Option<i64>, String)> {
    let (goal, rest) = number_ref(body.strip_prefix(PART_PREFIX)?)?;
    if let Some((after, text)) = rest.strip_prefix("after").and_then(number_ref) {
        return Some((goal, Some(after), text.to_string()));
    }
    Some((goal, None, rest.to_string()))
}

/// The goals in `messages` that still have work: a goal whose parts are all done leaves the list. `claims` are the
/// room's live claims; a live claim on `part:<N>` holds part N. A part that names a goal nobody stated is ignored.
pub fn open_goals(messages: &[Message], claims: &[Claim]) -> Vec<Goal> {
    let mut ordered: Vec<&Message> = messages.iter().collect();
    ordered.sort_by_key(|m| m.seq);
    let done: Vec<i64> = ordered
        .iter()
        .filter_map(|m| number_ref(m.body.strip_prefix(PART_DONE_PREFIX)?).map(|(n, _)| n))
        .collect();
    let mut goals: Vec<Goal> = ordered
        .iter()
        .filter_map(|m| {
            let text = m.body.strip_prefix(GOAL_PREFIX)?.trim();
            Some(Goal {
                seq: m.seq,
                text: text.to_string(),
                parts: Vec::new(),
            })
        })
        .collect();
    for m in &ordered {
        let Some((goal, after, text)) = parse_part(&m.body) else {
            continue;
        };
        let Some(g) = goals.iter_mut().find(|g| g.seq == goal) else {
            continue;
        };
        g.parts.push(Part {
            seq: m.seq,
            text,
            after,
            state: PartState::Open,
        });
    }
    let all: Vec<(i64, bool)> = goals
        .iter()
        .flat_map(|g| g.parts.iter().map(|p| (p.seq, done.contains(&p.seq))))
        .collect();
    for p in goals.iter_mut().flat_map(|g| g.parts.iter_mut()) {
        let held = claims.iter().find(|c| c.path == format!("part:{}", p.seq));
        p.state = if done.contains(&p.seq) {
            PartState::Done
        } else if let Some(c) = held {
            PartState::Held(c.owner.clone())
        } else {
            match p.after {
                Some(a) if all.iter().any(|&(s, d)| s == a && !d) => PartState::Blocked(a),
                _ => PartState::Open,
            }
        };
    }
    goals.retain(|g| g.parts.is_empty() || g.parts.iter().any(|p| p.state != PartState::Done));
    goals
}

/// The `goals:` section: only when the room has a goal.
pub(super) fn render(board: &Board, _now: Now, out: &mut String) {
    if board.goals.is_empty() {
        return;
    }
    section(out, "goals:", None);
    for g in board.goals.iter().take(BOARD_LIST_LIMIT) {
        let done = g
            .parts
            .iter()
            .filter(|p| p.state == PartState::Done)
            .count();
        out.push_str(&format!(
            "  #{} {} ({done} of {} parts done)\n",
            g.seq,
            safe_clip(&g.text, 120),
            g.parts.len()
        ));
        for p in g.parts.iter().take(BOARD_LIST_LIMIT) {
            let state = match &p.state {
                PartState::Open => "open".to_string(),
                PartState::Done => "done".to_string(),
                PartState::Held(who) => format!("held by {}", flat(who)),
                PartState::Blocked(a) => format!("blocked by #{a}"),
            };
            out.push_str(&format!(
                "    part #{} {state}: {}\n",
                p.seq,
                safe_clip(&p.text, 120)
            ));
        }
        more(out, g.parts.len(), "parts");
    }
    more(out, board.goals.len(), "goals");
}

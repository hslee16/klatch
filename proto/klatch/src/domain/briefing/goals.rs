//! The goal section of the briefing (#3054): the room's open goal and the parts someone can act on, so a late joiner
//! learns what the room is for before anything else. Text is escaped as a headline.

use super::{BRIEFING_HEADLINE_CHARS, Section, headline, name};
use crate::domain::{Goal, PartState};

/// The parts of a goal the briefing lists (held or open ones; done and blocked parts are counted, not listed).
const GOAL_PARTS_SHOWN: usize = 3;

pub(super) fn goals_section(goals: &[Goal]) -> Option<Section> {
    let g = goals.first()?;
    let done = g
        .parts
        .iter()
        .filter(|p| p.state == PartState::Done)
        .count();
    let mut lines = vec![format!(
        "goal #{}: \"{}\" ({done} of {} parts done)\n",
        g.seq,
        headline(&g.text, BRIEFING_HEADLINE_CHARS),
        g.parts.len()
    )];
    for p in g
        .parts
        .iter()
        .filter(|p| matches!(p.state, PartState::Open | PartState::Held(_)))
        .take(GOAL_PARTS_SHOWN)
    {
        let state = match &p.state {
            PartState::Held(who) => format!("held by {}", name(who)),
            _ => "open".to_string(),
        };
        lines.push(format!(
            "  part #{} {state}: \"{}\"\n",
            p.seq,
            headline(&p.text, BRIEFING_HEADLINE_CHARS)
        ));
    }
    Some(Section { lines })
}

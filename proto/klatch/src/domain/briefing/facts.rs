//! The facts-first briefing (#3057): in a room whose owner opted in, the recent `fact:` posts and the open
//! `decision:` asks are listed apart from the other asks, so evidence is read before anyone's recommendation.

use super::*;
use crate::domain::fact::fact_parts;

/// The facts listed, newest first (the rest are counted).
const FACTS_SHOWN: usize = 3;

/// The facts section, the open decisions, and the asks left for the usual list. Nothing is split off in a room that
/// did not opt in.
pub(super) fn split(input: &BriefingInput) -> (Option<Section>, Option<Section>, Vec<OpenAsk>) {
    let asks = input.board.asks.clone();
    if !input.board.facts_first {
        return (None, None, asks);
    }
    let (decisions, others): (Vec<OpenAsk>, Vec<OpenAsk>) = asks
        .into_iter()
        .partition(|a| ask_class(&a.text).0 == "decision");
    (
        facts_section(input.recent, input.now),
        decisions_section(&decisions, input.now),
        others,
    )
}

fn facts_section(recent: &[Message], now: i64) -> Option<Section> {
    let facts: Vec<(&Message, &str, &str)> = recent
        .iter()
        .rev()
        .filter_map(|m| fact_parts(&m.body).map(|(what, how)| (m, what, how)))
        .collect();
    if facts.is_empty() {
        return None;
    }
    let mut lines = vec![format!("facts: {}, newest first\n", facts.len())];
    for (m, what, how) in facts.into_iter().take(FACTS_SHOWN) {
        lines.push(format!(
            "  #{} {} {}: \"{}\" (how: \"{}\")\n",
            m.seq,
            name(&m.sender),
            span(now - m.ts),
            headline(what, BRIEFING_HEADLINE_CHARS),
            headline(how, BRIEFING_HEADLINE_CHARS)
        ));
    }
    Some(Section { lines })
}

fn decisions_section(asks: &[OpenAsk], now: i64) -> Option<Section> {
    let mut section = asks_section(asks, now)?;
    section.lines[0] = format!("open decisions: {}, oldest first\n", asks.len());
    Some(section)
}

//! The pre-finish print (#3059): what a member still owes when it says it is done. At most four lines, one per kind,
//! holding only room names and message numbers: nothing another member wrote is repeated, so it can be shown to the
//! member and to the human alike.

use crate::domain::{
    DM_PREFIX, Goal, Message, OpenAsk, PartState, flat, helper_word_target, is_ask, mentions,
};

/// The most numbers one line names; the rest are counted.
const SHOWN: usize = 8;

/// One room as the member sees it: its open asks, its open goals and its recent messages.
pub struct RoomOwed<'a> {
    pub room: &'a str,
    pub asks: &'a [OpenAsk],
    pub goals: &'a [Goal],
    pub messages: &'a [Message],
}

/// The lines for `me` over `rooms`, empty when nothing is owed.
pub fn prefinish_lines(me: &str, rooms: &[RoomOwed]) -> Vec<String> {
    let mut lists: [Vec<String>; 4] = Default::default();
    for r in rooms {
        let at = |seq: i64| format!("{} #{seq}", flat(r.room));
        let mine = || r.messages.iter().filter(|m| m.sender == me);
        for a in r.asks {
            let for_me = r.room.starts_with(DM_PREFIX) || mentions(&a.text, me);
            let replied = mine().any(|m| helper_word_target(&m.body) == Some(a.seq));
            if a.sender != me && for_me && !replied {
                lists[0].push(at(a.seq));
            }
        }
        // any later message of the member's own in the room counts as its reply to a mention
        let last_said = mine().map(|m| m.seq).max().unwrap_or(0);
        for m in r.messages {
            let plain = !is_ask(&m.body) && helper_word_target(&m.body).is_none();
            if m.sender != me && m.seq > last_said && plain && mentions(&m.body, me) {
                lists[1].push(at(m.seq));
            }
        }
        for g in r.goals {
            let held: Vec<i64> = g
                .parts
                .iter()
                .filter(|p| matches!(&p.state, PartState::Held(who) if who == me))
                .map(|p| p.seq)
                .collect();
            lists[2].extend(held.iter().map(|seq| at(*seq)));
            lists[3].extend(
                g.parts
                    .iter()
                    .filter(|p| matches!(p.state, PartState::Blocked(on) if held.contains(&on)))
                    .map(|p| at(p.seq)),
            );
        }
    }
    let labels = [
        "asks for you with no reply",
        "mentions of you with no reply",
        "parts you hold that are not done",
        "parts that wait on yours",
    ];
    labels
        .iter()
        .zip(lists)
        .filter(|(_, list)| !list.is_empty())
        .map(|(label, list)| {
            let more = match list.len().saturating_sub(SHOWN) {
                0 => String::new(),
                n => format!(" and {n} more"),
            };
            let shown: Vec<String> = list.into_iter().take(SHOWN).collect();
            format!("klatch: {label}: {}{more}", shown.join(", "))
        })
        .collect()
}

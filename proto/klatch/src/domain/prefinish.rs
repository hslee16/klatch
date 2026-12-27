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
    let mut owed = Owed::default();
    for r in rooms {
        owed.asks.extend(unanswered_asks(me, r));
        owed.mentions.extend(unanswered_mentions(me, r));
        for g in r.goals {
            let held = held_parts(me, g);
            owed.waiting.extend(at(r.room, waiting_on(&held, g)));
            owed.held.extend(at(r.room, held.into_iter()));
        }
    }
    [
        ("asks for you with no reply", owed.asks),
        ("mentions of you with no reply", owed.mentions),
        ("parts you hold that are not done", owed.held),
        ("parts that wait on yours", owed.waiting),
    ]
    .into_iter()
    .filter(|(_, list)| !list.is_empty())
    .map(|(label, list)| line(label, list))
    .collect()
}

/// What is owed, by kind, each entry as `room #seq`.
#[derive(Default)]
struct Owed {
    asks: Vec<String>,
    mentions: Vec<String>,
    held: Vec<String>,
    waiting: Vec<String>,
}

fn at<'a>(
    room: &'a str,
    seqs: impl Iterator<Item = i64> + 'a,
) -> impl Iterator<Item = String> + 'a {
    seqs.map(move |seq| format!("{} #{seq}", flat(room)))
}

/// The open asks for `me` (any ask in a DM) that `me` has not answered.
fn unanswered_asks(me: &str, r: &RoomOwed) -> Vec<String> {
    let dm = r.room.starts_with(DM_PREFIX);
    let replied = |seq| {
        let mut mine = r.messages.iter().filter(|m| m.sender == me);
        mine.any(|m| helper_word_target(&m.body) == Some(seq))
    };
    let owed = r.asks.iter().filter(|a| {
        let for_me = dm || mentions(&a.text, me);
        a.sender != me && for_me && !replied(a.seq)
    });
    at(r.room, owed.map(|a| a.seq)).collect()
}

/// The plain mentions of `me` after its last message: any later message of its own counts as its reply.
fn unanswered_mentions(me: &str, r: &RoomOwed) -> Vec<String> {
    let mine = r.messages.iter().filter(|m| m.sender == me);
    let last_said = mine.map(|m| m.seq).max().unwrap_or(0);
    let owed = r.messages.iter().filter(|m| {
        let later_from_another = m.sender != me && m.seq > last_said;
        later_from_another && is_plain(&m.body) && mentions(&m.body, me)
    });
    at(r.room, owed.map(|m| m.seq)).collect()
}

/// Neither an ask nor a helper word about one.
fn is_plain(body: &str) -> bool {
    !is_ask(body) && helper_word_target(body).is_none()
}

fn held_parts(me: &str, g: &Goal) -> Vec<i64> {
    let mine = |state: &PartState| matches!(state, PartState::Held(who) if who == me);
    g.parts
        .iter()
        .filter(|p| mine(&p.state))
        .map(|p| p.seq)
        .collect()
}

/// The parts of `g` blocked on one of `held`.
fn waiting_on<'a>(held: &'a [i64], g: &'a Goal) -> impl Iterator<Item = i64> + 'a {
    let blocked = |state: &PartState| matches!(state, PartState::Blocked(on) if held.contains(on));
    g.parts
        .iter()
        .filter(move |p| blocked(&p.state))
        .map(|p| p.seq)
}

/// One line naming at most [`SHOWN`] numbers and counting the rest.
fn line(label: &str, list: Vec<String>) -> String {
    let more = match list.len().saturating_sub(SHOWN) {
        0 => String::new(),
        n => format!(" and {n} more"),
    };
    let shown: Vec<String> = list.into_iter().take(SHOWN).collect();
    format!("klatch: {label}: {}{more}", shown.join(", "))
}

#[cfg(test)]
mod tests;

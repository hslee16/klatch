//! What the `post` and `dm` results say about their addressees (#3286, #3252), in `addressed`: the lines the direct
//! command prints on standard error, so a client over the gateway or over MCP can say them too. The five minute repeat
//! limit of the direct command does not apply. A failure to read the members says nothing: the post is already made.

use crate::domain::{Principal, addressee_state, gone_mentions, gone_note, mention_notes};
use crate::gateway::Gateway;
use crate::store::Store;
use serde_json::{Value, json};

/// One line per `@name` of a post to `room`.
pub(super) fn post_notes<S: Store>(
    g: &Gateway<S>,
    who: &Principal,
    (room, body): (&str, &str),
) -> Vec<String> {
    if !body.contains('@') {
        return Vec::new();
    }
    let Ok(members) = g.who(who, room) else {
        return Vec::new();
    };
    let (me, now) = (who.member.as_str(), g.now());
    let mut notes = mention_notes(body, me, &members, now);
    notes.extend(
        gone_mentions(body, me, &members, now)
            .into_iter()
            .map(|(_, note)| note),
    );
    notes
}

/// The one line for the addressee of a dm: not running, or what was seen of it. Judged by its latest record in any
/// room of the sender, as the direct command judges it.
pub(super) fn dm_notes<S: Store>(g: &Gateway<S>, who: &Principal, to: &str) -> Vec<String> {
    let Ok(rooms) = g.rooms(who) else {
        return Vec::new();
    };
    let all: Vec<_> = rooms
        .iter()
        .filter_map(|room| g.who(who, room).ok())
        .flatten()
        .collect();
    let Some(m) = all
        .iter()
        .filter(|m| m.name == to)
        // two rooms can tie to the second: the record that carries a status says more
        .max_by_key(|m| (m.last_seen, m.status.is_some()))
    else {
        return Vec::new();
    };
    let now = g.now();
    gone_note(m, &all, now)
        .or_else(|| addressee_state(m, now))
        .into_iter()
        .collect()
}

/// `result` with `addressed`, only when there is something to say.
pub(super) fn with_addressed(mut result: Value, notes: Vec<String>) -> Value {
    if !notes.is_empty() {
        result["addressed"] = json!(notes);
    }
    result
}

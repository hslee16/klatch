//! What a post over MCP says about the `@name`s in it (#3286, #3252): the lines `klatch post` prints on standard error.

use super::{Backend, Session};
use crate::domain::{gone_mentions, mention_notes};

impl<B: Backend + ?Sized> Session<'_, B> {
    /// One line per name, or `None` when there is nothing to say. A failure to read the members says nothing: the post
    /// is already made.
    pub(super) fn address_notes(&self, room: &str, body: &str) -> Option<Vec<String>> {
        if !body.contains('@') {
            return None;
        }
        let members = self.gateway.members_seen(self.who, room).ok()??;
        let (me, now) = (self.who.member.as_str(), self.gateway.now());
        let mut notes = mention_notes(body, me, &members, now);
        notes.extend(
            gone_mentions(body, me, &members, now)
                .into_iter()
                .map(|(_, note)| note),
        );
        (!notes.is_empty()).then_some(notes)
    }
}

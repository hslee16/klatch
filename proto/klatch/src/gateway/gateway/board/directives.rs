//! The recent directives of a room and who has answered them (#3063).

use super::*;
use crate::domain::{
    BoardMember, DIRECTIVE_PREFIX, DIRECTIVE_WORDS, Directive, directives, is_directive,
};

impl<S: Store> Gateway<S> {
    /// The directives of coordinating roles, counted over `members`. The answers are read only when there is one.
    pub(super) fn board_directives(
        &self,
        room: &str,
        now: i64,
        members: &[BoardMember],
    ) -> Result<Vec<Directive>> {
        let given = self.store.words(room, &[DIRECTIVE_PREFIX])?;
        let authorised = self.coordinators_among(&given);
        if !given.iter().any(|m| is_directive(m, &authorised)) {
            return Ok(Vec::new());
        }
        let names: Vec<&str> = members.iter().map(|m| m.name.as_str()).collect();
        let messages = self.store.words(room, &DIRECTIVE_WORDS)?;
        Ok(directives(&messages, &authorised, &names, now))
    }
}

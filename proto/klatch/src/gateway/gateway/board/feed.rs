//! Verified gh-watch lines from the feed room, folded into the lobby's PR lifecycle and merge queue (#1726).
//!
//! GitHub owns two facts the board used to take from builders' words: a PR was opened and a PR was merged. gh-watch
//! (#1337) posts both into the feed room (#1404) as fixed-template lines. This file reads them for the board and hands
//! the folds the same words a member would have posted, so `domain::open_prs` and `domain::merge_queue` stay the only
//! folds. Order of trust (owner decision 2026-12-02): a verified feed line, then an integrator or human word, then a
//! builder word; an unverified builder word keeps working as before, and `ready:` stays a builder word.
//!
//! A feed line counts only when its sender is the member `gh-watch`, that member holds a live credential a human
//! issued (the evidence level `credentialed`, read now like a role, so a revoked credential stops counting) AND the
//! message itself is attributed `Verified` (#2338: any local process may type the name `gh-watch`). The text is
//! parsed exactly (see `domain::feed_fact`), so no free text rides along, and the board shows only fixed words.

use super::*;

/// The room whose board folds the feed: the one the integrator and the builders' words live in. Every other room (a
/// side room, a direct message) is left as it was, so a PR opened on GitHub is not announced into rooms it is not about.
const FOLD_ROOM: &str = "lobby";

impl<S: Store> Gateway<S> {
    /// `words` of `room` with the facts of the verified feed lines folded in, in time order. Unchanged when the room is
    /// not the lobby, when there is no feed room or no gh-watch line in it, or when gh-watch holds no live credential.
    pub(super) fn with_feed(&self, room: &str, words: Vec<Message>) -> Result<Vec<Message>> {
        if room != FOLD_ROOM {
            return Ok(words);
        }
        let lines = self.verified_feed()?;
        if lines.is_empty() {
            return Ok(words);
        }
        let fed = crate::domain::fed_words(&lines, &words);
        Ok(crate::domain::interleave(words, fed))
    }

    /// The feed room's lines from the sender that may state GitHub's facts: the verified messages of the member named
    /// `gh-watch`, and only while it holds a live credential. Read only (no admission, no cursor, no presence): the board shows PR numbers and two
    /// fixed words, nothing a line says.
    fn verified_feed(&self) -> Result<Vec<Message>> {
        let lines = self
            .store
            .words(crate::domain::FEED_ROOM, &[crate::domain::FEED_MARK])?;
        let mut mine: Vec<Message> = lines
            .into_iter()
            .filter(|m| {
                m.sender == crate::domain::FEED_SENDER
                    && m.attribution == crate::domain::Attribution::Verified
            })
            .collect();
        if !mine.is_empty() && !self.is_credentialed(crate::domain::FEED_SENDER)? {
            mine.clear();
        }
        Ok(mine)
    }
}

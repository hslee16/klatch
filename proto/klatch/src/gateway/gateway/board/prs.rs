//! The open pull requests section of the board (item 84).

use super::*;

impl<S: Store> Gateway<S> {
    /// Whether a `merged` (a word, or a release note) from `who` ends a PR: the human, an integrator or a credentialed
    /// member (#2034, #2118). Read now, like a role.
    fn confirms_merged(&self, who: &str) -> Result<bool> {
        Ok(who == "admin"
            || self.role_of(who)? == Some(Role::Integrator)
            || self.is_credentialed(who)?)
    }

    /// The pull requests the log says are open (item 84), each with the holder of its live `pr:N` claim. One that no
    /// message ended and whose claim was last released with a note that says merged is dropped when the releaser
    /// confirms it: the claim's note is the other way to say a PR is over, with the same rule as the word (#2118). From
    /// anyone else the note is a claim: the PR stays open and the board says who claimed it.
    pub(super) fn open_prs_of(&self, room: &str, now: i64) -> Result<Vec<crate::domain::OpenPr>> {
        let words = self.store.words(room, &crate::domain::PR_WORDS)?;
        // verified gh-watch lines from the feed room state the facts GitHub owns (#1726)
        let words = self.with_feed(room, words)?;
        // a `merged:` word ends a PR only from the human, an integrator or a credentialed member (#2034); the sender's
        // standing is read now, once per sender, like a role
        let mut confirming: Vec<String> = Vec::new();
        let mut asked: Vec<&str> = Vec::new();
        for m in words
            .iter()
            .filter(|m| m.body.starts_with(crate::domain::MERGED_PREFIX))
        {
            let who = m.sender.as_str();
            if asked.contains(&who) {
                continue;
            }
            asked.push(who);
            if self.confirms_merged(who)? {
                confirming.push(who.to_string());
            }
        }
        let mut prs = crate::domain::open_prs(&words, &|who| confirming.iter().any(|c| c == who));
        if prs.is_empty() {
            return Ok(prs);
        }
        let claims = self.store.claims(room, now)?;
        for pr in &mut prs {
            let path = pr.path();
            pr.holder = claims
                .iter()
                .find(|c| c.path == path)
                .map(|c| c.owner.clone());
        }
        let mut open = Vec::with_capacity(prs.len());
        for mut pr in prs {
            let released = match pr.holder {
                None => self
                    .store
                    .last_release(room, &pr.path())?
                    .filter(|r| crate::domain::is_merged_note(&r.note)),
                Some(_) => None,
            };
            if let Some(r) = released {
                if self.confirms_merged(&r.owner)? {
                    continue;
                }
                pr.merged_claim.get_or_insert(r.owner);
            }
            open.push(pr);
        }
        Ok(open)
    }
}

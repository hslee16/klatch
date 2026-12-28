//! The open pull requests section of the board (item 84).

use super::*;
use crate::domain::Attribution;

impl<S: Store> Gateway<S> {
    /// Whether `who` ends a PR by standing alone: the human, or an integrator whose name holds no live credential.
    /// A credentialed integrator is counted with the other credentialed members, only for a message posted with the
    /// credential, since anyone may type the name (#2437). Read now, like a role.
    fn merges_by_role(&self, who: &str) -> Result<bool> {
        Ok(who == "admin"
            || (self.role_of(who)? == Some(Role::Integrator) && !self.is_credentialed(who)?))
    }

    /// Whether a merged release note of `who`, attributed as `attribution`, ends a PR: the rule of the word. A role
    /// stands alone; a credential counts only for a release made with it (#2436).
    pub(in crate::gateway::gateway) fn release_confirms(
        &self,
        who: &str,
        attribution: Attribution,
    ) -> Result<bool> {
        Ok(self.merges_by_role(who)?
            || (attribution == Attribution::Verified && self.is_credentialed(who)?))
    }

    /// When the PR of the claim path `path` was last said to be open in `room`, by a member or the feed.
    pub(in crate::gateway::gateway) fn pr_opened(
        &self,
        room: &str,
        path: &str,
    ) -> Result<Option<i64>> {
        let Some(number) = path.strip_prefix("pr:").and_then(|n| n.parse().ok()) else {
            return Ok(None);
        };
        let words = self.store.words(room, &crate::domain::PR_WORDS)?;
        let words = self.with_feed(room, words)?;
        Ok(crate::domain::last_opened(&words, number))
    }

    /// The pull requests the log says are open (item 84), each with the holder of its live `pr:N` claim. One that no
    /// message ended and whose claim was last released with a note that says merged is dropped when the releaser
    /// confirms it: the claim's note is the other way to say a PR is over, with the same rule as the word (#2118). From
    /// anyone else the note is a claim: the PR stays open and the board says who claimed it.
    /// A note older than the latest `pr:` word of the PR is about its earlier life and is not read (#2443).
    pub(super) fn open_prs_of(&self, room: &str, now: i64) -> Result<Vec<crate::domain::OpenPr>> {
        let words = self.store.words(room, &crate::domain::PR_WORDS)?;
        // verified gh-watch lines from the feed room state the facts GitHub owns (#1726)
        let words = self.with_feed(room, words)?;
        // a `merged:` word ends a PR only from the human, an integrator or a credentialed member (#2034); the sender's
        // standing is read now, once per sender, like a role. The credential counts only for a message that was itself
        // posted with it (#2338): anyone may type a member's name, so the name alone is not the member.
        let mut by_role: Vec<String> = Vec::new();
        let mut credentialed: Vec<String> = Vec::new();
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
            if self.merges_by_role(who)? {
                by_role.push(who.to_string());
            }
            if self.is_credentialed(who)? {
                credentialed.push(who.to_string());
            }
        }
        let claims = self.store.claims(room, now)?;
        // the records come first: the opener of a pull request is its first claimant, live or not
        let mut claimed = self.store.pr_claims(room)?;
        claimed.extend(claims.iter().cloned());
        let mut said = crate::domain::claimed_words(&claimed, &words);
        said.extend(words.iter().cloned());
        let mut prs = crate::domain::open_prs(&said, &|m| {
            by_role.contains(&m.sender)
                || (m.attribution == Attribution::Verified && credentialed.contains(&m.sender))
        });
        if prs.is_empty() {
            return Ok(prs);
        }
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
                    .filter(|r| crate::domain::is_merged_note(&r.note))
                    .filter(|r| {
                        crate::domain::last_opened(&words, pr.number).is_none_or(|o| o <= r.ts)
                    }),
                Some(_) => None,
            };
            if let Some(r) = released {
                if self.release_confirms(&r.owner, r.attribution)? {
                    continue;
                }
                if pr.merged_claim.is_none() {
                    pr.merged_claim = Some(r.owner);
                    pr.merged_claim_ts = Some(r.ts);
                }
            }
            open.push(pr);
        }
        Ok(open)
    }
}

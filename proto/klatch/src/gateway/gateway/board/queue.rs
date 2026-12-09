//! The merge queue section of the board (#864).

use super::*;

impl<S: Store> Gateway<S> {
    /// The merge queue of a room (#864) and who holds `merge:main`. The queue words are read by prefix at any depth;
    /// the state words count only from an integrator or the human, so the role of each distinct sender of one is
    /// looked up now (a role granted or removed later applies to the words already posted).
    pub(super) fn merge_queue_of(
        &self,
        room: &str,
        now: i64,
    ) -> Result<(
        Vec<crate::domain::QueueEntry>,
        Option<String>,
        Option<crate::domain::Halt>,
    )> {
        let words = self.store.words(room, &crate::domain::QUEUE_WORDS)?;
        // a verified gh-watch `PR #N merged` line is GitHub's word that the PR merged (#1726)
        let words = self.with_feed(room, words)?;
        let claims = self.store.claims(room, now)?;
        let merge_holder = claims
            .iter()
            .find(|c| crate::domain::is_merge_claim(&c.path))
            .map(|c| c.owner.clone());
        if words.is_empty() {
            return Ok((Vec::new(), merge_holder, None));
        }
        // an integrator word counts by role; when the integrator name holds a live credential it must also have been
        // posted with it, since anyone may type the name (#2437)
        let mut vouched: Vec<String> = Vec::new();
        let mut vouched_verified: Vec<String> = Vec::new();
        let mut asked: Vec<&str> = Vec::new();
        for m in words
            .iter()
            .filter(|m| !m.body.starts_with(crate::domain::READY_PREFIX))
        {
            let who = m.sender.as_str();
            if asked.contains(&who) {
                continue;
            }
            asked.push(who);
            if who == "admin" {
                vouched.push(who.to_string());
            } else if self.role_of(who)? == Some(Role::Integrator) {
                if self.is_credentialed(who)? {
                    vouched_verified.push(who.to_string());
                } else {
                    vouched.push(who.to_string());
                }
            }
        }
        // a `merged:` word also ends a PR from a credentialed member (#2034); asked once per sender, read now like a role
        let mut credentialed: Vec<String> = Vec::new();
        let mut asked: Vec<&str> = Vec::new();
        for m in words
            .iter()
            .filter(|m| m.body.starts_with(crate::domain::MERGED_PREFIX))
        {
            let who = m.sender.as_str();
            if !asked.contains(&who) {
                asked.push(who);
                if self.is_credentialed(who)? {
                    credentialed.push(who.to_string());
                }
            }
        }
        let trusted = |m: &Message| {
            vouched.contains(&m.sender)
                || (m.attribution == crate::domain::Attribution::Verified
                    && vouched_verified.contains(&m.sender))
        };
        // only a message posted with the credential speaks for its member (#2338)
        let confirms = |m: &Message| {
            m.attribution == crate::domain::Attribution::Verified
                && credentialed.contains(&m.sender)
        };
        let halt = crate::domain::merge_halt(&words, &trusted);
        let mut queue = crate::domain::merge_queue(&words, &trusted, &confirms);
        for e in &mut queue {
            let path = e.path();
            e.owner = claims
                .iter()
                .find(|c| c.path == path)
                .map(|c| c.owner.clone());
        }
        Ok((queue, merge_holder, halt))
    }
}

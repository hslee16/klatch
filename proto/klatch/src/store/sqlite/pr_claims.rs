//! The record of claims on `pr:N` (#3248).

use super::*;
use crate::domain::{Claim, Result, pr_claim_number};

/// At most this many pull requests are remembered per room, the newest first.
pub(super) const PR_CLAIM_CAP: i64 = 500;

impl SqliteStore {
    /// Remember that `path` was claimed, if it names a pull request: the first claimant and time stay, the reason is
    /// the latest one that says anything.
    pub(super) fn record_pr_claim(
        &self,
        (room, path): (&str, &str),
        (owner, title): (&str, &str),
        now: i64,
    ) -> Result<()> {
        if pr_claim_number(path).is_none() {
            return Ok(());
        }
        self.exec(
            "INSERT INTO pr_claims(room,path,owner,title,since) VALUES(?1,?2,?3,?4,?5)
             ON CONFLICT(room,path) DO UPDATE SET title=excluded.title WHERE excluded.title<>''",
            params![room, path, owner, title, now],
        )?;
        self.exec(
            "DELETE FROM pr_claims WHERE room=?1 AND path NOT IN
             (SELECT path FROM pr_claims WHERE room=?1 ORDER BY since DESC, path DESC LIMIT ?2)",
            params![room, PR_CLAIM_CAP],
        )?;
        Ok(())
    }

    pub(super) fn recorded_pr_claims(&self, room: &str) -> Result<Vec<Claim>> {
        self.rows(
            "SELECT path,owner,title,since FROM pr_claims WHERE room=?1 ORDER BY since, path",
            params![room],
            |r| {
                Ok(Claim {
                    path: r.get(0)?,
                    owner: r.get(1)?,
                    reason: r.get(2)?,
                    expires: 0,
                    scope: String::new(),
                    since: r.get(3)?,
                })
            },
        )
    }
}

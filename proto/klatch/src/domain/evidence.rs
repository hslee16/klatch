//! The identity evidence level of a member (#1410): how much klatch holds that says who a member is. It is shown by
//! `who` and the board and is read by nothing else: no rule, refusal, warning or admin act looks at it, and it is
//! strictly separate from admin authority (the passphrase, #1271).
//!
//! The levels, from what klatch already records and with no new collection:
//! - `unverified`: no evidence; the name is only what the caller typed.
//! - `evidenced`: klatch holds a session record for the member, made when it resolved the name from a harness session
//!   (the registry record and the ancestry walk that says which harness session this is, #877, #880). It is shown only
//!   while that session is not known to have ended (#3270): not after `SessionEnd` wrote its status, and not where
//!   `who --probe` finds the process gone. That is no proof of a live agent, since a caller can name a session.
//! - `credentialed`: a human issued the member a credential (`klatch worker issue`), and it is live.

/// How much identity evidence klatch holds for a member. Display only; grants nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EvidenceLevel {
    #[default]
    Unverified,
    Evidenced,
    Credentialed,
}

impl EvidenceLevel {
    /// The level to show when the member's session is, or is not, known to have ended (#3270): a session record
    /// is no evidence once it has; a credential does not depend on the session.
    #[must_use]
    pub fn unless_ended(self, ended: bool) -> Self {
        match self {
            Self::Evidenced if ended => Self::Unverified,
            level => level,
        }
    }

    /// The word shown on `who`, the board and the wire.
    pub fn word(self) -> &'static str {
        match self {
            EvidenceLevel::Unverified => "unverified",
            EvidenceLevel::Evidenced => "evidenced",
            EvidenceLevel::Credentialed => "credentialed",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_are_fixed_and_the_default_is_no_evidence() {
        assert_eq!(EvidenceLevel::default(), EvidenceLevel::Unverified);
        let words: Vec<_> = [
            EvidenceLevel::Unverified,
            EvidenceLevel::Evidenced,
            EvidenceLevel::Credentialed,
        ]
        .map(EvidenceLevel::word)
        .to_vec();
        assert_eq!(words, ["unverified", "evidenced", "credentialed"]);
    }
}

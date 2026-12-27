//! The `CredentialStore` area of the store seam; `Store` in the parent module combines every area.

use crate::domain::Result;
use crate::store::{CredentialRecord, NewCredential, NewStatsCredential, StatsCredentialRecord};

pub trait CredentialStore {
    /// Register a credential for a member. A member that holds a live one (not revoked, not expired) cannot be given
    /// another until it is revoked or lapses. The default registers nothing.
    fn issue_credential(&self, _credential: &NewCredential, _now: i64) -> Result<()> {
        Err(crate::domain::Error::Invalid(
            "this store keeps no credentials".into(),
        ))
    }

    fn credential(&self, _member: &str) -> Result<Option<CredentialRecord>> {
        Ok(None)
    }

    /// Revoke a member's credential; false when there is none or it was already revoked.
    fn revoke_credential(&self, _member: &str, _now: i64) -> Result<bool> {
        Ok(false)
    }

    /// Renew a live credential on use: move its expiry to `now + idle`, never past its cap, and only when that gains
    /// at least `step` seconds (or reaches the cap), so a burst of requests writes once. Returns the new expiry, or
    /// `None` when nothing changed: no credential, revoked, expired, not renewable (cap 0) or no gain worth writing.
    fn renew_credential(&self, _member: &str, _now: i64, _step: i64) -> Result<Option<i64>> {
        Ok(None)
    }

    fn credentials(&self) -> Result<Vec<CredentialRecord>> {
        Ok(Vec::new())
    }

    /// Register a stats credential (#3067). A name that holds a live one cannot be given another. The default
    /// registers nothing.
    fn issue_stats_credential(&self, _credential: &NewStatsCredential, _now: i64) -> Result<()> {
        Err(crate::domain::Error::Invalid(
            "this store keeps no credentials".into(),
        ))
    }

    fn stats_credential(&self, _member: &str) -> Result<Option<StatsCredentialRecord>> {
        Ok(None)
    }

    fn stats_credentials(&self) -> Result<Vec<StatsCredentialRecord>> {
        Ok(Vec::new())
    }

    /// Revoke a name's stats credential; false when there is none or it was already revoked.
    fn revoke_stats_credential(&self, _member: &str) -> Result<bool> {
        Ok(false)
    }

    /// Count one read in the day's audit row of this credential. The default refuses: a read that cannot be counted
    /// is not answered.
    fn note_stats_read(&self, _member: &str, _now: i64) -> Result<()> {
        Err(crate::domain::Error::Invalid(
            "this store keeps no audit of stats reads".into(),
        ))
    }
}

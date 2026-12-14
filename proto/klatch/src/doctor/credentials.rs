//! The credential expiry check of `klatch doctor` (#2864).

use super::{Report, Status};
use klatch::sync::within;
use std::path::Path;

/// A credential with under a day of hard life left (#2864): the doctor warns before it ends, because a service whose
/// credential has ended fails every call and nothing else says so. Reads the credentials read-only with the key the
/// other checks use; names members and times, never a token or its hash. Says nothing when there is no readable store
/// or no credential that has not ended.
pub(super) fn check_credential_expiry(r: &mut Report, home: Option<&Path>) {
    let Some(db) = super::store::store_path(home).filter(|d| d.exists()) else {
        return;
    };
    if klatch::store::encrypt::is_plaintext(&db) {
        return;
    }
    let asked = db.clone();
    let ends = within(super::store::KEYSTORE_PATIENCE, move || {
        let key = klatch::member::custody::current_key(&asked)
            .ok()
            .flatten()?;
        klatch::store::SqliteStore::read_credential_ends(&asked, &key).ok()
    })
    .flatten();
    report_credential_expiry(r, ends.unwrap_or_default(), klatch::member::now());
}

/// The lines for the (member, expiry, cap) of credentials not revoked, at `now`: one warning naming each that ends
/// within 24 hours, else one ok line while any still stands; nothing when all have ended.
pub(super) fn report_credential_expiry(r: &mut Report, ends: Vec<(String, i64, i64)>, now: i64) {
    use klatch::domain::time_left::{WARN_BELOW_SECS, hard_end, time_left};
    let live: Vec<(String, i64)> = ends
        .into_iter()
        .map(|(m, expires, cap)| (m, hard_end(expires, cap) - now))
        .filter(|(_, left)| *left > 0)
        .collect();
    if live.is_empty() {
        return;
    }
    let near: Vec<String> = live
        .iter()
        .filter(|(_, left)| *left < WARN_BELOW_SECS)
        .map(|(m, left)| format!("{} ends in {}", klatch::domain::shown(m), time_left(*left)))
        .collect();
    if near.is_empty() {
        r.add(
            Status::Ok,
            format!(
                "credentials: {} live, none ends within 24 hours",
                live.len()
            ),
            None,
        );
    } else {
        r.add(
            Status::Warn,
            format!("credentials ending within 24 hours: {}", near.join("; ")),
            Some("a member whose credential ends fails every call without a word; see `klatch worker list`, then issue a new bundle before it ends (`klatch worker issue`, DOGFOOD.md section 10.5 for the status room)"),
        );
    }
}

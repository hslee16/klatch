//! The older-copy check of `klatch doctor` (#2868): the store's own count of administrative acts against the count
//! kept beside the key.

use super::{Report, Status};
use klatch::sync::within;
use std::path::Path;

/// Compares the generation inside the store with the one kept beside its key, read-only with the key the other
/// checks use. Says nothing when there is no readable store or no count was ever kept.
pub(super) fn check_generation(r: &mut Report, home: Option<&Path>) {
    let Some(db) = super::store::store_path(home).filter(|d| d.exists()) else {
        return;
    };
    if klatch::store::encrypt::is_plaintext(&db) {
        return;
    }
    let asked = db.clone();
    let seen = within(super::store::KEYSTORE_PATIENCE, move || {
        let key = klatch::member::custody::current_key(&asked)
            .ok()
            .flatten()?;
        // the kept number first, so an act recorded between the two reads is not reported as an older copy (#2934)
        let outside = klatch::member::custody::recorded_generation(&asked);
        let inside = klatch::store::SqliteStore::read_generation(&asked, &key).ok()?;
        Some((inside, outside))
    })
    .flatten();
    if let Some((inside, outside)) = seen {
        report_generation(r, inside, outside);
    }
}

/// The line for the count inside the store and the count beside the key: a warning when the store is behind.
pub(super) fn report_generation(r: &mut Report, inside: u64, outside: Option<u64>) {
    let Some(outside) = outside else { return };
    if inside >= outside {
        // equal or higher counts are all the check sees: not which acts, nor what else the file lacks (#2977)
        r.add(
            Status::Ok,
            format!("store generation: {inside} administrative acts recorded, the number kept beside the key says {outside}; this does not show that nothing is missing"),
            None,
        );
    } else {
        r.add(
            Status::Warn,
            format!("store generation: this store has recorded {inside} administrative acts but the key's record says {outside}, so it looks like an older copy of the file"),
            Some("restore the newer store file from a backup or sync history; to use this copy on purpose, run one command with KLATCH_ACCEPT_OLDER_STORE=1"),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(inside: u64, outside: Option<u64>) -> Vec<(Status, String)> {
        let mut r = Report { lines: Vec::new() };
        report_generation(&mut r, inside, outside);
        r.lines.into_iter().map(|l| (l.0, l.1)).collect()
    }

    #[test]
    fn nothing_is_said_when_no_count_was_kept_beside_the_key() {
        assert!(lines(3, None).is_empty());
    }

    #[test]
    fn a_store_level_with_or_ahead_of_the_record_is_ok() {
        assert_eq!(lines(3, Some(3))[0].0, Status::Ok);
        assert_eq!(lines(4, Some(3))[0].0, Status::Ok);
    }

    #[test]
    fn an_ok_line_claims_no_more_than_the_check_can_show() {
        let level = lines(3, Some(3)).remove(0).1;
        assert!(!level.contains("none missing"), "{level}");
        assert!(level.contains("does not show"), "{level}");
        let ahead = lines(4, Some(3)).remove(0).1;
        assert!(ahead.contains("beside the key says 3"), "{ahead}");
    }

    #[test]
    fn a_store_behind_the_record_is_a_warning_naming_the_override() {
        let got = lines(2, Some(5));
        assert_eq!(got[0].0, Status::Warn);
        assert!(got[0].1.contains("older copy"), "{:?}", got[0].1);
    }
}

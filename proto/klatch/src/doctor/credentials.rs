//! The credential expiry check of `klatch doctor` (#2864).

use super::{Report, Status};
use klatch::domain::bundle_form::BundleForm;
use klatch::sync::within;
use std::path::Path;

/// A credential with under a day of hard life left (#2864): the doctor warns before it ends, because a service whose
/// credential has ended fails every call and nothing else says so. Also says when live credentials mix keyed and keyless
/// bundles (#2853). Reads the credentials read-only with the key the other checks use; names members and times, never a
/// token or its hash. Says nothing when there is no readable store or no credential that has not ended.
pub(super) fn check_credentials(r: &mut Report, home: Option<&Path>) {
    let Some(db) = super::store::store_path(home).filter(|d| d.exists()) else {
        return;
    };
    if klatch::store::encrypt::is_plaintext(&db) {
        return;
    }
    let asked = db.clone();
    let read = within(super::store::KEYSTORE_PATIENCE, move || {
        let key = klatch::member::custody::current_key(&asked)
            .ok()
            .flatten()?;
        let ends = klatch::store::SqliteStore::read_credential_ends(&asked, &key).ok()?;
        let issues = klatch::store::SqliteStore::read_credential_issues(&asked, &key).ok();
        Some((ends, issues.unwrap_or_default()))
    })
    .flatten();
    let (ends, issues) = read.unwrap_or_default();
    let now = klatch::member::now();
    report_credential_expiry(r, ends, now);
    let live = issues
        .into_iter()
        .filter(|(_, expires, _)| *expires > now)
        .map(|(m, _, detail)| (m, detail.as_deref().and_then(BundleForm::from_detail)))
        .collect();
    report_credential_forms(r, live);
}

/// The line for the (member, bundle form) of the live credentials (#2853): a warning when keyed and keyless ones are
/// both recorded; an ok line when keyless ones stand beside credentials whose form was never recorded, since those are
/// not guessed at; nothing otherwise.
pub(super) fn report_credential_forms(r: &mut Report, live: Vec<(String, Option<BundleForm>)>) {
    let named = |form| {
        live.iter()
            .filter(|(_, f)| *f == form)
            .map(|(m, _)| klatch::domain::shown(m).to_string())
            .collect::<Vec<_>>()
    };
    let keyed = named(Some(BundleForm::Keyed));
    let keyless = named(Some(BundleForm::Keyless));
    let unknown = named(None).len();
    if keyless.is_empty() {
        return;
    }
    if keyed.is_empty() {
        if unknown > 0 {
            r.add(
                Status::Ok,
                format!(
                    "credential bundles: {} keyless, {unknown} with no recorded form (issued by an earlier klatch), so a keyed and keyless mix cannot be ruled out",
                    keyless.len()
                ),
                None,
            );
        }
        return;
    }
    let more = if unknown > 0 {
        format!("; {unknown} more with no recorded form")
    } else {
        String::new()
    };
    r.add(
        Status::Warn,
        format!(
            "live credentials mix keyed and keyless bundles: keyed (holds the store key): {}; keyless: {}{more}",
            keyed.join(", "),
            keyless.join(", ")
        ),
        Some("a worker with a keyed bundle can open the store itself, so revocation, clearance and seals do not bind it (#2853). If its work needs no hooks and no `wait --only`, `--from` or `--peek`, run `klatch worker revoke NAME`, delete the old bundle (it still holds the store key) and issue again with `--keyless`"),
    );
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

#[cfg(test)]
mod form_tests {
    use super::*;
    use BundleForm::{Keyed, Keyless};

    fn lines(forms: &[(&str, Option<BundleForm>)]) -> Vec<(Status, String)> {
        let mut r = Report { lines: Vec::new() };
        let forms = forms.iter().map(|(m, f)| (m.to_string(), *f)).collect();
        report_credential_forms(&mut r, forms);
        r.lines.into_iter().map(|l| (l.0, l.1)).collect()
    }

    #[test]
    fn one_form_says_nothing() {
        assert!(lines(&[]).is_empty());
        assert!(lines(&[("a", Some(Keyed)), ("b", Some(Keyed))]).is_empty());
        assert!(lines(&[("a", Some(Keyless))]).is_empty());
        assert!(lines(&[("a", None), ("b", Some(Keyed))]).is_empty());
        assert!(lines(&[("a", None)]).is_empty());
    }

    #[test]
    fn a_mix_is_warned_about_and_counts_the_unrecorded() {
        let l = lines(&[("a", Some(Keyed)), ("b", Some(Keyless)), ("c", None)]);
        assert_eq!(l.len(), 1);
        assert!(matches!(l[0].0, Status::Warn));
        assert!(
            l[0].1.contains("keyed (holds the store key): a;"),
            "{}",
            l[0].1
        );
        assert!(l[0].1.contains("keyless: b"), "{}", l[0].1);
        assert!(l[0].1.contains("1 more"), "{}", l[0].1);
    }

    #[test]
    fn keyless_beside_unrecorded_is_not_called_a_mix() {
        let l = lines(&[("b", Some(Keyless)), ("c", None)]);
        assert_eq!(l.len(), 1);
        assert!(matches!(l[0].0, Status::Ok));
        assert!(l[0].1.contains("cannot be ruled out"), "{}", l[0].1);
    }
}

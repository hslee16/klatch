//! The credential expiry check of `klatch doctor` (#2864).

use super::{Report, Status};
use klatch::domain::bundle_form::BundleForm;
use klatch::sync::within;
use std::path::Path;

/// A credential in the last tenth of its own life, or ended (#2864, #2947): the doctor warns, because a service whose
/// credential has ended fails every call and nothing else says so. Also says when live credentials mix keyed and keyless
/// bundles (#2853). Reads the credentials read-only with the key the other checks use; names members and times, never a
/// token or its hash. Says nothing when there is no readable store or every credential is past its hard end.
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
        Some("a worker with a keyed bundle can open the store itself, so revocation, clearance and seals do not bind it (#2853). If its work needs no `claim --anchor`, `wake` or hook extras (`--checkpoint`, `--passive-claims`, `--pre-edit-warn`, `--pre-edit-claims`), run `klatch worker revoke NAME`, delete the old bundle (it still holds the store key) and issue again with `--keyless`, with `KLATCH_SOCKET` naming a running `klatch-server daemon`"),
    );
}

/// The lines for the (member, issue time, expiry, cap) of credentials not revoked, at `now`: one warning naming each
/// that is in the last tenth of its life or has ended idle, else one ok line while any still stands; nothing when all
/// are past their hard end.
pub(super) fn report_credential_expiry(
    r: &mut Report,
    ends: Vec<(String, i64, i64, i64)>,
    now: i64,
) {
    use klatch::domain::time_left::{hard_end, time_left, warn_from};
    let mut live = 0;
    let mut near = Vec::new();
    for (member, issued, expires, cap) in ends {
        let end = hard_end(expires, cap);
        if end <= now {
            continue;
        }
        let member = klatch::domain::shown(&member);
        if expires <= now {
            // idle for its whole timeout: it is never renewed again, however much of the cap is left
            near.push(format!("{member} has ended"));
            continue;
        }
        live += 1;
        if now >= warn_from(issued, end, now) {
            near.push(format!("{member} ends in {}", time_left(end - now)));
        }
    }
    if !near.is_empty() {
        r.add(
            Status::Warn,
            format!("credentials ending or ended: {}", near.join("; ")),
            Some("a member whose credential ends fails every call without a word; see `klatch worker list`, then issue a new bundle (`klatch worker issue`, DOGFOOD.md section 10.5 for the status room), or `klatch worker revoke NAME` for one no longer used"),
        );
    } else if live > 0 {
        r.add(
            Status::Ok,
            format!("credentials: {live} live, none in the last tenth of its life"),
            None,
        );
    }
}

#[cfg(test)]
mod expiry_tests {
    use super::*;

    const NOW: i64 = 1_800_000_000;
    const DAY: i64 = 86_400;

    fn lines(ends: &[(&str, i64, i64, i64)]) -> Vec<(Status, String)> {
        let mut r = Report { lines: Vec::new() };
        let ends = ends
            .iter()
            .map(|(m, i, e, c)| (m.to_string(), *i, *e, *c))
            .collect();
        report_credential_expiry(&mut r, ends, NOW);
        r.lines.into_iter().map(|l| (l.0, l.1)).collect()
    }

    #[test]
    fn a_default_credential_is_not_warned_about_until_its_last_tenth() {
        let fresh = lines(&[("a", NOW - 1, NOW + 3599, NOW - 1 + DAY)]);
        assert!(matches!(fresh[0].0, Status::Ok), "{}", fresh[0].1);
        let before = lines(&[("a", NOW + 8641 - DAY, NOW + 3000, NOW + 8641)]);
        assert!(matches!(before[0].0, Status::Ok), "{}", before[0].1);
        let at = lines(&[("a", NOW + 8640 - DAY, NOW + 3000, NOW + 8640)]);
        assert!(matches!(at[0].0, Status::Warn), "{}", at[0].1);
        assert!(at[0].1.contains("a ends in 2h 24m"), "{}", at[0].1);
    }

    #[test]
    fn a_long_credential_is_warned_about_days_ahead() {
        let l = lines(&[("a", NOW - 28 * DAY, NOW + 3000, NOW + 2 * DAY)]);
        assert!(matches!(l[0].0, Status::Warn), "{}", l[0].1);
        assert!(l[0].1.contains("a ends in 2d 0h"), "{}", l[0].1);
    }

    #[test]
    fn an_unrecorded_issue_time_still_warns_a_day_ahead() {
        let l = lines(&[("a", 0, NOW + 3600, 0), ("b", 0, NOW + 2 * DAY, 0)]);
        assert!(matches!(l[0].0, Status::Warn), "{}", l[0].1);
        assert!(l[0].1.contains("a ends in 1h 0m"), "{}", l[0].1);
        assert!(!l[0].1.contains("b "), "{}", l[0].1);
    }

    #[test]
    fn an_idle_lapsed_credential_is_named_as_ended_however_early_in_its_life() {
        let l = lines(&[("a", NOW - 7200, NOW - 3600, NOW - 7200 + DAY)]);
        assert!(matches!(l[0].0, Status::Warn), "{}", l[0].1);
        assert!(l[0].1.contains("a has ended"), "{}", l[0].1);
    }

    #[test]
    fn past_the_hard_end_nothing_is_said() {
        assert!(lines(&[("a", NOW - DAY, NOW - 1, NOW)]).is_empty());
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
        // the advice names what a keyless worker still cannot do, not what the gateway now serves
        let mut r = Report { lines: Vec::new() };
        let mixed = vec![
            ("a".to_string(), Some(Keyed)),
            ("b".to_string(), Some(Keyless)),
        ];
        report_credential_forms(&mut r, mixed);
        let fix = r.lines[0].2.as_deref().unwrap_or_default().to_string();
        assert!(fix.contains("claim --anchor"), "{fix}");
        assert!(fix.contains("KLATCH_SOCKET"), "{fix}");
        assert!(!fix.contains("wait --only"), "{fix}");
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

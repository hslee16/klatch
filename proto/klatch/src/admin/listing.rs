//! The read-only listings: the audit, the refusals and the review queue. Pointers and outcomes, never message text.
//! The audit detail can hold a reviewer's or a judge's deny reason, so every text field is shown with `body_flat`
//! (#2525): one line, hidden and reordering characters escaped, and a backslash left alone, so the paths and targets
//! the store already keeps escaped are not escaped twice.

use super::*;
use klatch::domain::body_flat;

/// One listing line: how long ago, then the other fields, tab separated.
fn aged_line(now: i64, ts: i64, fields: &[&str]) -> String {
    let mut line = format!("{}s ago", klatch::domain::secs_between(now, ts));
    for f in fields {
        line.push('\t');
        line.push_str(f);
    }
    line
}

/// The text of the filter's refusal, and the check clap runs on `--action`.
pub(super) fn valid_action(name: &str) -> std::result::Result<String, String> {
    if klatch::store::valid_audit_action(name) {
        Ok(name.to_string())
    } else {
        Err("an action is 1 to 64 of a-z, 0-9, -, _, : and .".to_string())
    }
}

/// One audit row, of `admin audit` and of the role command `act audit`: one function, so what it escapes cannot differ.
pub(crate) fn audit_line(now: i64, a: &klatch::domain::AuditRecord) -> String {
    aged_line(
        now,
        a.ts,
        &[&a.action, &body_flat(&a.target), &body_flat(&a.detail)],
    )
}

/// The lines of the audit listing: the rows, newest first, then (default view only) one fixed line when operational
/// `forwarded-ignored` rows were left out (#1490). `only` is the exact action to show; it is checked again below the
/// transport, so a caller other than clap cannot send a bad name to a query.
fn audit_lines(
    t: &dyn Transport,
    now: i64,
    limit: usize,
    only: Option<&str>,
) -> Result<Vec<String>> {
    let page = t.admin_audit_page(limit, only)?;
    let mut lines: Vec<String> = page.rows.iter().map(|a| audit_line(now, a)).collect();
    if page.hidden > 0 {
        let action = klatch::store::FORWARDED_IGNORED_ACTION;
        lines.push(format!(
            "{} {action} rows hidden: --action {action} shows them",
            page.hidden
        ));
    }
    Ok(lines)
}

pub(super) fn audit(t: &dyn Transport, limit: usize, only: Option<&str>) -> Result<()> {
    for line in audit_lines(t, now(), limit, only)? {
        println!("{line}");
    }
    Ok(())
}

/// The lines of `admin refusals` and of the role command `act refusals` (#2355): the age, then the member, room, operation and rule, tab separated. The text of a
/// refusal can come from a client that proved nothing (a member name no one issued), so each field is shown flat and
/// with hidden and reordering characters escaped (#2255).
pub(crate) fn refusal_lines(t: &dyn Transport, now: i64, limit: usize) -> Result<Vec<String>> {
    Ok(t.admin_refusals(limit)?
        .iter()
        .map(|r| {
            aged_line(
                now,
                r.ts,
                &[
                    &klatch::domain::safe_line(&r.member),
                    &klatch::domain::safe_line(&r.room),
                    &klatch::domain::safe_line(&r.operation),
                    &klatch::domain::safe_line(&r.rule),
                ],
            )
        })
        .collect())
}

pub(super) fn refusals(t: &dyn Transport, limit: usize) -> Result<()> {
    for line in refusal_lines(t, now(), limit)? {
        println!("{line}");
    }
    Ok(())
}

/// The first of the two that is not empty, else `fallback`.
fn or_else<'a>(value: &'a str, fallback: &'a str) -> &'a str {
    if value.is_empty() { fallback } else { value }
}

/// The verdict word, or `waiting` with the rules' flag when there is one (a waiting row's detail is that flag).
fn waiting_or_verdict(r: &klatch::store::QueuedReview) -> String {
    match (r.verdict.is_empty(), r.detail.is_empty()) {
        (true, false) => format!("waiting [{}]", body_flat(&r.detail)),
        (true, true) => "waiting".to_string(),
        _ => r.verdict.clone(),
    }
}

/// One line of `admin review-queue`, tab separated.
fn queue_line(now: i64, r: &klatch::store::QueuedReview) -> String {
    format!(
        "{}\t{}s ago\t{}#{}\t{}\t{}\t{}\t{}",
        r.id,
        klatch::domain::secs_between(now, r.ts),
        body_flat(&r.room),
        r.seq,
        body_flat(or_else(&r.to_room, &r.to_label)),
        waiting_or_verdict(r),
        or_else(&r.applied, "-"),
        body_flat(&r.requester)
    )
}

pub(super) fn review_queue(t: &dyn Transport, limit: usize) -> Result<()> {
    let now = now();
    for r in t.review_queue(limit)? {
        println!("{}", queue_line(now, &r));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_listing_line_is_the_age_then_tab_separated_fields() {
        assert_eq!(aged_line(100, 40, &["a", "b"]), "60s ago\ta\tb");
    }

    /// Five real admin acts, then `n` operational notes of ignored forwarded headers (the newest rows), as the human.
    fn after_acts_then_notes(n: usize) -> impl Transport {
        use klatch::gateway::areas::Admin;
        use klatch::session::Backend;
        let store = klatch::store::SqliteStore::open_in_memory().unwrap();
        let g = std::rc::Rc::new(klatch::gateway::Gateway::new(
            store,
            klatch::gateway::SystemClock,
            klatch::gateway::AllowAll,
        ));
        let t =
            klatch::gateway::Direct::new(g.clone(), klatch::domain::Principal::verified("human"));
        for i in 0..5 {
            t.admin_pause(i % 2 == 0).unwrap();
        }
        for _ in 0..n {
            g.note_forwarded_ignored("requests=1 x-real-ip=1").unwrap();
        }
        t
    }

    /// #2255: a refusal row written for a made-up member name, as an unauthenticated client can cause.
    fn after_a_refusal_for(member: &str) -> impl Transport {
        use klatch::store::{NewRefusal, PolicyStore};
        let store = klatch::store::SqliteStore::open_in_memory().unwrap();
        store
            .record_refusal(
                &NewRefusal::new(member, "r\u{202e}oom", "credential", "credential"),
                50,
            )
            .unwrap();
        let g = std::rc::Rc::new(klatch::gateway::Gateway::new(
            store,
            klatch::gateway::SystemClock,
            klatch::gateway::AllowAll,
        ));
        klatch::gateway::Direct::new(g, klatch::domain::Principal::verified("human"))
    }

    #[test]
    fn the_refusal_listing_escapes_bidi_zero_width_and_tag_characters_in_the_member_and_room() {
        let t = after_a_refusal_for("a\u{202e}b\u{200b}c\u{e0041}d");
        let lines = refusal_lines(&t, 100, 10).unwrap();
        assert_eq!(lines.len(), 1, "{lines:?}");
        for hidden in ['\u{202e}', '\u{200b}', '\u{e0041}'] {
            assert!(!lines[0].contains(hidden), "{:?}", lines[0]);
        }
        assert!(
            lines[0].contains("a\\u{202e}b\\u{200b}c\\u{e0041}d"),
            "{:?}",
            lines[0]
        );
        assert!(lines[0].contains("r\\u{202e}oom"), "{:?}", lines[0]);
    }

    #[test]
    fn the_refusal_listing_keeps_an_ordinary_name_and_the_tab_layout() {
        let t = after_a_refusal_for("alice");
        let lines = refusal_lines(&t, 100, 10).unwrap();
        assert_eq!(lines.len(), 1);
        assert!(lines[0].starts_with("50s ago\talice\t"), "{:?}", lines[0]);
        assert!(
            lines[0].ends_with("\tcredential\tcredential"),
            "{:?}",
            lines[0]
        );
    }

    #[test]
    fn the_default_view_keeps_the_real_acts_in_sight_and_says_how_many_notes_it_hid() {
        let t = after_acts_then_notes(30);
        let lines = audit_lines(&t, 100, 20, None).unwrap();
        assert_eq!(lines.len(), 6, "{lines:#?}");
        assert!(
            lines[..5]
                .iter()
                .all(|l| l.contains("\tpause\t") || l.contains("\tresume\t")),
            "{lines:#?}"
        );
        assert_eq!(
            lines[5],
            "30 forwarded-ignored rows hidden: --action forwarded-ignored shows them"
        );
    }

    #[test]
    fn the_default_view_with_no_notes_has_no_hidden_line() {
        let t = after_acts_then_notes(0);
        let lines = audit_lines(&t, 100, 20, None).unwrap();
        assert_eq!(lines.len(), 5, "{lines:#?}");
        assert!(lines.iter().all(|l| !l.contains("hidden")));
    }

    #[test]
    fn an_action_filter_shows_only_those_rows_and_honours_the_limit() {
        let t = after_acts_then_notes(30);
        let all = audit_lines(&t, 100, 100, Some("forwarded-ignored")).unwrap();
        assert_eq!(all.len(), 30);
        assert!(all.iter().all(|l| l.contains("\tforwarded-ignored\t")));
        let some = audit_lines(&t, 100, 7, Some("forwarded-ignored")).unwrap();
        assert_eq!(some.len(), 7, "no hidden line with a filter");
        let acts = audit_lines(&t, 100, 20, Some("pause")).unwrap();
        assert_eq!(acts.len(), 3, "three of the five acts paused, two resumed");
        assert!(
            audit_lines(&t, 100, 20, Some("nothing-of-this-name"))
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn an_action_name_is_checked_against_the_action_charset() {
        for ok in ["pause", "forwarded-ignored", "rotate-label-key", "a_b:c.d"] {
            assert!(valid_action(ok).is_ok(), "{ok}");
        }
        for bad in ["", "Pause", "a b", "a;b", "x\ny", "a'b", &"a".repeat(65)] {
            assert!(valid_action(bad).is_err(), "{bad:?}");
        }
        let t = after_acts_then_notes(0);
        assert!(audit_lines(&t, 100, 20, Some("Bad Name")).is_err());
    }

    #[test]
    fn a_waiting_row_lists_its_flag_in_brackets_and_a_resolved_row_its_verdict() {
        use klatch::store::QueuedReview;
        let row = |verdict: &str, detail: &str| QueuedReview {
            verdict: verdict.into(),
            detail: detail.into(),
            ..QueuedReview::default()
        };
        assert_eq!(waiting_or_verdict(&row("", "")), "waiting");
        assert_eq!(
            waiting_or_verdict(&row("", "screen:injection")),
            "waiting [screen:injection]"
        );
        assert_eq!(
            waiting_or_verdict(&row("", "a\tb\nc")),
            "waiting [a b c]",
            "control characters are flattened"
        );
        assert_eq!(waiting_or_verdict(&row("deny", "by r: no")), "deny");
    }

    #[test]
    fn an_empty_field_falls_back() {
        assert_eq!(or_else("", "waiting"), "waiting");
        assert_eq!(or_else("ok", "waiting"), "ok");
    }

    /// The planted text: a right-to-left override, a zero width space and a tag character (#2525).
    const PLANTED: &str = "a\u{202e}b\u{200b}c\u{e0041}d";
    const SHOWN: &str = "a\\u{202e}b\\u{200b}c\\u{e0041}d";

    fn assert_escaped(line: &str, fields: usize) {
        for hidden in ['\u{202e}', '\u{200b}', '\u{e0041}'] {
            assert!(!line.contains(hidden), "{line:?}");
        }
        assert_eq!(line.matches(SHOWN).count(), fields, "{line:?}");
    }

    fn after_an_audit_row(target: &str, detail: &str) -> impl Transport {
        use klatch::store::{NewAudit, PolicyStore};
        let store = klatch::store::SqliteStore::open_in_memory().unwrap();
        store
            .record_audit(&NewAudit::new("reviewer", target, detail), 50)
            .unwrap();
        let g = std::rc::Rc::new(klatch::gateway::Gateway::new(
            store,
            klatch::gateway::SystemClock,
            klatch::gateway::AllowAll,
        ));
        klatch::gateway::Direct::new(g, klatch::domain::Principal::verified("human"))
    }

    #[test]
    fn the_audit_listing_escapes_hidden_characters_in_the_target_and_detail() {
        let t = after_an_audit_row(PLANTED, PLANTED);
        let lines = audit_lines(&t, 100, 10, None).unwrap();
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert_escaped(&lines[0], 2);
    }

    /// A path is stored already escaped (`audit_path`, #1809): showing it adds no second layer, and a backslash,
    /// Japanese text and an emoji sequence read as before.
    #[test]
    fn the_audit_listing_keeps_an_escaped_path_and_ordinary_text_as_stored() {
        let detail =
            "C:\\backups\\a \\u{5c}u{202e} \u{65e5}\u{3000}\u{672c} \u{1f468}\u{200d}\u{1f469}";
        let t = after_an_audit_row("r=internal", detail);
        let lines = audit_lines(&t, 100, 10, None).unwrap();
        assert!(
            lines[0].ends_with(&format!("\treviewer\tr=internal\t{detail}")),
            "{:?}",
            lines[0]
        );
    }

    #[test]
    fn the_review_queue_line_escapes_hidden_characters_in_every_text_field() {
        use klatch::store::QueuedReview;
        let mut row = QueuedReview {
            room: PLANTED.into(),
            to_room: PLANTED.into(),
            requester: PLANTED.into(),
            detail: PLANTED.into(),
            ..QueuedReview::default()
        };
        assert_escaped(&queue_line(100, &row), 4);
        // a plain item names the label instead of a target room
        row.to_room.clear();
        row.to_label = PLANTED.into();
        assert_escaped(&queue_line(100, &row), 4);
    }

    #[test]
    fn an_ordinary_review_queue_line_keeps_its_layout() {
        use klatch::store::QueuedReview;
        let row = QueuedReview {
            id: 3,
            room: "vault".into(),
            seq: 7,
            ts: 40,
            to_label: "public".into(),
            requester: "alice".into(),
            ..QueuedReview::default()
        };
        assert_eq!(
            queue_line(100, &row),
            "3\t60s ago\tvault#7\tpublic\twaiting\t-\talice"
        );
    }
}

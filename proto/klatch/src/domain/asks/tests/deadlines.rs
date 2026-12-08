use super::*;

#[test]
fn a_deadline_in_the_ask_text_is_read_as_utc() {
    // 2026-11-20 is 20777 days after the epoch
    let day = 20_777 * 86_400;
    let cases = [
        ("seeking: a review (by 2026-11-20)", Some(day + 86_399)),
        (
            "seeking: a review (by 2026-11-20 14:30)",
            Some(day + 14 * 3600 + 30 * 60),
        ),
        (
            "seeking: a (by 2026-11-19) b (by 2026-11-20)",
            Some(day + 86_399),
        ),
        ("seeking: a review by 2026-11-20", None),
        ("seeking: a review (by tomorrow)", None),
        ("seeking: a review (by 2026-13-40)", None),
        ("seeking: a review (by 2026-11-20 25:00)", None),
        ("seeking: nothing", None),
    ];
    for (text, want) in cases {
        assert_eq!(ask_deadline(text), want, "{text}");
    }
}

#[test]
fn civil_days_counts_real_calendar_days_only() {
    let cases = [
        ("1970-01-01", Some(0)),
        ("2000-02-29", Some(11_016)),
        ("2026-11-20", Some(20_777)),
        ("1900-02-29", None),
        ("2026-02-29", None),
        ("2026-04-31", None),
        ("2026-00-10", None),
        ("2026-12-32", None),
        ("2026-11-20-1", None),
        ("2026-11", None),
        ("2026-11-x", None),
    ];
    for (date, want) in cases {
        assert_eq!(civil_days(date), want, "{date}");
    }
}

#[test]
fn a_deadline_moves_the_stale_threshold_and_shows_on_the_summary() {
    let day = 20_777 * 86_400;
    let a = open_asks(
        &[msg(
            3,
            "asker",
            "seeking: x (by 2026-11-20)",
            day - 3 * 86_400,
        )],
        &[],
    )
    .remove(0);
    assert_eq!(
        a.stale_after(60),
        (3 * 86_400 + 86_399) / 10,
        "a dated ask is reported at a tenth of its span, not at the deadline (#526)"
    );
    assert!(
        a.summary(day - 86_400).contains("due in 1d"),
        "{}",
        a.summary(day - 86_400)
    );
    assert!(
        a.summary(day + 86_400 + 3600).contains("overdue 1h"),
        "{}",
        a.summary(day + 86_400 + 3600)
    );
    let plain = open_asks(&[msg(4, "asker", "seeking: y", 0)], &[]).remove(0);
    assert_eq!(plain.stale_after(60), 60);
    let past = open_asks(
        &[msg(
            5,
            "asker",
            "seeking: z (by 2026-11-20)",
            day + 86_400 * 2,
        )],
        &[],
    )
    .remove(0);
    assert_eq!(
        past.stale_after(60),
        60,
        "a deadline before the ask was posted never lowers the default"
    );
}

/// #526: the notice of a dated ask comes at a tenth of the span between the post and the deadline, and never before the
/// room default: a week-long ask is not quiet for a week, a ten-minute one is not told in a minute.
#[test]
fn a_dated_ask_is_reported_at_a_tenth_of_its_span_and_never_before_the_default() {
    let day = 20_777 * 86_400;
    let dated = |posted: i64| {
        open_asks(
            &[msg(1, "asker", "seeking: x (by 2026-11-20)", posted)],
            &[],
        )
        .remove(0)
    };
    // posted a week before the end of the deadline day: span 7 days + 86_399 s
    let week = dated(day - 7 * 86_400);
    assert_eq!(week.stale_after(60), (7 * 86_400 + 86_399) / 10);
    // posted a minute before the end of the day: a tenth of the span is under the default, so the default holds
    let close = dated(day + 86_399 - 60);
    assert_eq!(close.stale_after(60), 60);
    assert_eq!(close.stale_after(30), 30);
    // an ask with no date keeps the default
    let plain = open_asks(&[msg(2, "asker", "seeking: y", 0)], &[]).remove(0);
    assert_eq!(plain.stale_after(60), 60);
}

/// #2381: any member can write the date, so a year or a clock no calendar has is no deadline, never an overflow.
#[test]
fn a_year_past_9999_or_a_signed_field_is_no_deadline() {
    let texts = [
        "seeking: x (by 999999999999-01-01)",
        "seeking: x (by 292277026597-01-01)",
        "seeking: x (by 9223372036854775807-12-31 23:59)",
        "seeking: x (by 10000-01-01)",
        "seeking: x (by +2026-11-20)",
        "seeking: x (by 2026-+11-20)",
        "seeking: x (by 2026-11-+20)",
        "seeking: x (by 2026-11-20 -5:-30)",
        "seeking: x (by 2026-11-20 +5:30)",
        "seeking: x (by 2026-11-20 5:+30)",
        "seeking: x (by 2026-11-20 -9223372036854775808:00)",
    ];
    for text in texts {
        assert_eq!(ask_deadline(text), None, "{text}");
    }
}

#[test]
fn the_last_year_read_is_9999() {
    // 9999-12-31 is 2_932_896 days after the epoch
    assert_eq!(
        ask_deadline("seeking: x (by 9999-12-31 23:59)"),
        Some(2_932_896 * 86_400 + 23 * 3600 + 59 * 60)
    );
}

#[test]
fn an_ask_with_a_huge_year_is_shown_and_ages_as_an_undated_one() {
    let a = open_asks(
        &[msg(1, "asker", "seeking: x (by 999999999999-01-01)", 1000)],
        &[],
    )
    .remove(0);
    assert_eq!(a.stale_after(60), 60);
    assert_eq!(a.summary(2000), "");
}

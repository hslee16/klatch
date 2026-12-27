use super::*;

#[test]
fn a_version_is_found_in_the_words_claude_prints() {
    assert_eq!(
        parse_version("2.1.325 (Claude Code)"),
        Some(Version(2, 1, 325))
    );
    assert_eq!(parse_version("claude v2.1.9"), Some(Version(2, 1, 9)));
    assert_eq!(parse_version("2.1.325-beta.1"), Some(Version(2, 1, 325)));
    assert_eq!(parse_version("2.1"), None);
    assert_eq!(parse_version("no version here"), None);
    assert_eq!(parse_version(""), None);
}

#[test]
fn versions_compare_numerically_not_as_text() {
    assert!(Version(2, 1, 1000) > Version(2, 1, 319));
    assert!(Version(2, 10, 0) > Version(2, 9, 999));
}

#[test]
fn only_a_version_below_the_floor_turns_the_wake_hook_off() {
    assert_eq!(
        wake_support(Some("2.1.223 (Claude Code)")),
        Support::Unsupported(Version(2, 1, 223))
    );
    assert!(!wake_support(Some("2.1.223")).wake_enabled());
    assert!(wake_support(Some("2.1.224")).wake_enabled());
    assert!(wake_support(Some("3.0.0")).wake_enabled());
}

#[test]
fn the_retired_watcher_needs_the_asyncrewake_floor() {
    let why = wake_support(Some("2.1.318")).retired_watcher_refusal();
    assert!(why.unwrap().contains("2.1.319"));
    assert!(
        wake_support(Some("2.1.319"))
            .retired_watcher_refusal()
            .is_none()
    );
    assert!(
        wake_support(Some("2.0.1"))
            .retired_watcher_refusal()
            .is_some()
    );
    assert!(wake_support(None).retired_watcher_refusal().is_none());
}

#[test]
fn a_probe_that_cannot_tell_leaves_the_hook_on() {
    assert!(matches!(wake_support(None), Support::Unknown(_)));
    assert!(matches!(wake_support(Some("garbage")), Support::Unknown(_)));
    assert!(wake_support(None).wake_enabled());
    assert!(wake_support(Some("garbage")).wake_enabled());
}

#[test]
fn a_probe_with_no_answer_says_why_and_leaves_the_hook_on() {
    for (probe, words) in [
        (ClaudeProbe::Missing, "not on the PATH"),
        (ClaudeProbe::Silent, "did not answer within 5 seconds"),
        (
            ClaudeProbe::Broken("Resource temporarily unavailable".into()),
            "Resource temporarily unavailable",
        ),
    ] {
        let support = wake_support_of(&probe);
        assert!(matches!(support, Support::Unknown(_)), "{probe:?}");
        assert!(support.wake_enabled());
        assert!(support.say().contains(words), "{}", support.say());
    }
    assert_eq!(
        wake_support_of(&ClaudeProbe::Answered("2.1.325 (Claude Code)".into())),
        Support::Supported(Version(2, 1, 325))
    );
    assert!(matches!(
        wake_support_of(&ClaudeProbe::Answered("no version".into())),
        Support::Unknown(_)
    ));
}

/// Owner decision 2026-12-05: no answer is tried once more, then refused.
#[test]
fn a_probe_that_is_silent_once_and_then_answers_succeeds() {
    let calls = std::cell::Cell::new(0);
    let got = probe_with(|| {
        calls.set(calls.get() + 1);
        if calls.get() == 1 {
            ClaudeProbe::Silent
        } else {
            ClaudeProbe::Answered("2.1.325 (Claude Code)".into())
        }
    });
    assert_eq!(got, ClaudeProbe::Answered("2.1.325 (Claude Code)".into()));
    assert_eq!(calls.get(), 2);
}

#[test]
fn a_probe_that_fails_twice_is_refused_with_the_reason_after_one_retry() {
    for first in [ClaudeProbe::Silent, ClaudeProbe::Broken("first".into())] {
        let calls = std::cell::Cell::new(0);
        let got = probe_with(|| {
            calls.set(calls.get() + 1);
            if calls.get() == 1 {
                first.clone()
            } else {
                ClaudeProbe::Broken("second".into())
            }
        });
        assert_eq!(got, ClaudeProbe::Broken("second".into()));
        assert_eq!(calls.get(), 2, "exactly one retry");
    }
    let calls = std::cell::Cell::new(0);
    let got = probe_with(|| {
        calls.set(calls.get() + 1);
        ClaudeProbe::Silent
    });
    assert_eq!(got, ClaudeProbe::Silent);
    assert_eq!(calls.get(), 2);
}

#[test]
fn a_claude_that_is_not_on_the_path_is_not_retried() {
    let calls = std::cell::Cell::new(0);
    let got = probe_with(|| {
        calls.set(calls.get() + 1);
        ClaudeProbe::Missing
    });
    assert_eq!(got, ClaudeProbe::Missing);
    assert_eq!(calls.get(), 1, "retrying cannot put claude on the PATH");
    assert!(wake_support_of(&got).say().contains("not on the PATH"));
}

#[test]
fn an_answer_is_not_retried() {
    let calls = std::cell::Cell::new(0);
    probe_with(|| {
        calls.set(calls.get() + 1);
        ClaudeProbe::Answered("2.1.325".into())
    });
    assert_eq!(calls.get(), 1);
}

/// The total bound is stated: two limits and the pause (11 seconds of production limit and pause at most).
#[test]
fn the_total_probe_time_is_two_limits_and_one_pause() {
    assert_eq!(probe_bound(), PATIENCE * 2 + RETRY_PAUSE);
    assert!(probe_bound() <= Duration::from_millis(10_050));
}

/// #1866, #1878: the probe's limit is the production five seconds unless the test seam names another, and the seam
/// needs both variables.
#[test]
fn the_probe_limit_is_five_seconds_unless_the_test_seam_names_one() {
    use std::ffi::OsString;
    let v = |t: &str| Some(OsString::from(t));
    assert_eq!(patience_from(None, None), PATIENCE);
    assert_eq!(patience_from(v("100"), None), PATIENCE, "no seams, no seam");
    assert_eq!(patience_from(None, v("1")), PATIENCE);
    assert_eq!(patience_from(v("100"), v("1")), Duration::from_millis(100));
    for bad in ["0", "-3", "soon", ""] {
        assert_eq!(patience_from(v(bad), v("1")), PATIENCE, "{bad:?}");
    }
}

#[test]
fn a_limit_is_said_in_seconds_or_milliseconds() {
    assert_eq!(said(Duration::from_secs(5)), "5 seconds");
    assert_eq!(said(Duration::from_millis(150)), "150 ms");
    assert_eq!(said(Duration::from_millis(1500)), "1500 ms");
}

#[test]
fn a_measured_version_is_kept_and_no_answer_is_not() {
    let calls = std::cell::Cell::new(0);
    let ask = |kept: &Kept, keep, probe: ClaudeProbe| {
        kept.support(keep, || {
            calls.set(calls.get() + 1);
            probe
        })
    };
    let long = Duration::from_secs(3600);
    let answer = || ClaudeProbe::Answered("2.1.325".into());
    let kept = Kept::new();
    for _ in 0..2 {
        assert!(matches!(
            ask(&kept, long, ClaudeProbe::Silent),
            Support::Unknown(_)
        ));
    }
    assert_eq!(calls.get(), 2, "no answer is asked for again");
    let measured = Support::Supported(Version(2, 1, 325));
    assert_eq!(ask(&kept, long, answer()), measured);
    assert_eq!(ask(&kept, long, ClaudeProbe::Missing), measured);
    assert_eq!(calls.get(), 3, "the kept version is not probed again");
    assert!(matches!(
        ask(&kept, Duration::ZERO, ClaudeProbe::Missing),
        Support::Unknown(_)
    ));
    assert_eq!(calls.get(), 4, "an old reading is measured again");
}

#[test]
fn the_sentence_names_the_version_the_floor_and_what_still_works() {
    let s = wake_support(Some("2.0.1")).say();
    assert!(s.contains("2.0.1") && s.contains("2.1.224") && s.contains("off"));
    assert!(s.contains("next prompt"));
    assert!(!s.contains('\u{2014}'));
}

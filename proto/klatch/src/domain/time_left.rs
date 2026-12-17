//! How long a credential has left (#2864): `2d 3h`, `5h 20m`, `12m`, `40s`, or `ended`. Two seconds of life shows as
//! seconds so a credential about to end never reads as `0m`.

/// How far ahead of its end a credential with no usable issue time is warned about.
const UNRECORDED_WARN_SECS: i64 = 24 * 3600;

/// The moment from which a credential ending at `end` is warned about (#2947): the start of the last tenth, rounded up,
/// of its own life from `issued`. An issue time that is not recorded (zero or less), not before the end, or after `now`
/// says nothing about the life, so the warning then starts a day before the end. Never after `end`: an ended credential
/// is always past it.
pub fn warn_from(issued: i64, end: i64, now: i64) -> i64 {
    let window = if issued <= 0 || issued >= end || issued > now {
        UNRECORDED_WARN_SECS
    } else {
        // 0 < issued < end, so the life is positive and cannot overflow
        (end - issued - 1) / 10 + 1
    };
    end.saturating_sub(window)
}

/// The text for `secs` seconds left: the two largest whole units from days, hours and minutes, else seconds; `ended`
/// at zero or below.
pub fn time_left(secs: i64) -> String {
    if secs <= 0 {
        return "ended".to_string();
    }
    let (d, h, m) = (secs / 86_400, secs % 86_400 / 3600, secs % 3600 / 60);
    if d > 0 {
        format!("{d}d {h}h")
    } else if secs >= 3600 {
        format!("{h}h {m}m")
    } else if secs >= 60 {
        format!("{m}m")
    } else {
        format!("{secs}s")
    }
}

/// The moment a credential ends for good: its cap, or its expiry when it has none (a credential from before renewal).
pub fn hard_end(expires: i64, cap: i64) -> i64 {
    if cap > 0 { cap } else { expires }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_left_is_the_two_largest_units() {
        assert_eq!(time_left(2 * 86_400 + 3 * 3600 + 59), "2d 3h");
        assert_eq!(time_left(5 * 3600 + 20 * 60 + 7), "5h 20m");
        assert_eq!(time_left(12 * 60 + 30), "12m");
        assert_eq!(time_left(40), "40s");
        assert_eq!(time_left(0), "ended");
        assert_eq!(time_left(-5), "ended");
    }

    #[test]
    fn the_warning_starts_at_the_last_tenth_of_the_own_life() {
        let (issued, end) = (1_000_000, 1_000_000 + 86_400);
        assert_eq!(warn_from(issued, end, issued + 1), end - 8640);
        assert_eq!(
            warn_from(issued, issued + 2_592_000, issued),
            issued + 2_332_800
        );
        // a tenth is rounded up, so the shortest life still has a warning second
        assert_eq!(warn_from(100, 105, 101), 104);
    }

    #[test]
    fn an_unusable_issue_time_warns_a_day_ahead_instead() {
        let (now, end) = (1_000_000, 1_500_000);
        for issued in [0, -5, i64::MIN, end, end + 1, now + 1, i64::MAX] {
            assert_eq!(warn_from(issued, end, now), end - 86_400, "{issued}");
        }
    }

    #[test]
    fn an_ended_credential_is_always_past_the_warning_start() {
        for issued in [i64::MIN, -1, 0, 1, 50, 99, 100, 101, i64::MAX] {
            for end in [i64::MIN, 0, 100] {
                assert!(warn_from(issued, end, 100) <= end, "{issued} {end}");
            }
        }
    }

    #[test]
    fn the_hard_end_is_the_cap_or_else_the_expiry() {
        assert_eq!(hard_end(100, 500), 500);
        assert_eq!(hard_end(100, 0), 100);
    }
}

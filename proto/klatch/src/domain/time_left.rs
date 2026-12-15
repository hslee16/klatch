//! How long a credential has left (#2864): `2d 3h`, `5h 20m`, `12m`, `40s`, or `ended`. Two seconds of life shows as
//! seconds so a credential about to end never reads as `0m`.

/// A credential with less than this many seconds of hard life left is warned about by `klatch doctor`.
pub const WARN_BELOW_SECS: i64 = 24 * 3600;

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
    fn the_hard_end_is_the_cap_or_else_the_expiry() {
        assert_eq!(hard_end(100, 500), 500);
        assert_eq!(hard_end(100, 0), 100);
    }
}

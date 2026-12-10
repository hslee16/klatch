//! The descriptor budget of `--max-connections` (#2676, from #2399): a value the soft `RLIMIT_NOFILE` cannot carry is
//! refused at start, with the numbers used. The limit is only read here, never raised.

use anyhow::{Result, bail};

/// Descriptors one daemon connection is assumed to cost. An estimate from the review of 2026-12-07, not a measurement.
pub(crate) const DESCRIPTORS_PER_CONNECTION: u64 = 5;
/// Descriptors kept back for the store, the listener, the logs and the signal and standard streams.
pub(crate) const HEADROOM: u64 = 64;

/// The soft `RLIMIT_NOFILE` of this process, or `None` when it is unlimited or cannot be read (then nothing is refused).
pub(crate) fn soft_limit() -> Option<u64> {
    let mut lim = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: `lim` is a valid, writable rlimit for the whole call; getrlimit only writes into it.
    let rc = unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut lim) };
    if rc != 0 || lim.rlim_cur == libc::RLIM_INFINITY {
        return None;
    }
    // rlim_t is u64 here but narrower on some targets
    #[allow(clippy::useless_conversion)]
    Some(u64::from(lim.rlim_cur))
}

/// Refuse a `max_connections` that `soft` descriptors cannot carry. `None` means no known limit.
pub(crate) fn check(max_connections: usize, soft: Option<u64>) -> Result<()> {
    let Some(soft) = soft else { return Ok(()) };
    let need = (max_connections as u64)
        .saturating_mul(DESCRIPTORS_PER_CONNECTION)
        .saturating_add(HEADROOM);
    if need <= soft {
        return Ok(());
    }
    let most = soft.saturating_sub(HEADROOM) / DESCRIPTORS_PER_CONNECTION;
    bail!(
        "--max-connections {max_connections} needs about {need} descriptors ({DESCRIPTORS_PER_CONNECTION} per connection, an estimate, \
         plus {HEADROOM} kept for the store, the listener and the logs), but the soft descriptor limit (RLIMIT_NOFILE) is {soft}; \
         the most it carries is {most}. Lower --max-connections, or raise the limit before starting (for example `ulimit -n`)"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_the_limit_cannot_carry_is_refused_with_the_numbers() {
        // 100 * 5 + 64 = 564 > 256
        let e = format!("{:#}", check(100, Some(256)).expect_err("too many"));
        for part in [
            "--max-connections 100",
            "564",
            "256",
            "5 per connection",
            "64 kept",
            "estimate",
            "38",
        ] {
            assert!(e.contains(part), "{part}: {e}");
        }
    }

    #[test]
    fn a_value_the_limit_can_carry_starts() {
        assert!(check(38, Some(256)).is_ok()); // 38 * 5 + 64 = 254
        assert!(check(39, Some(256)).is_err()); // 259
        assert!(
            check(32, Some(256)).is_ok(),
            "the default carries on a 256 limit"
        );
        assert!(
            check(usize::MAX, None).is_ok(),
            "no known limit refuses nothing"
        );
        assert!(
            check(usize::MAX, Some(u64::MAX - 1)).is_err(),
            "no overflow"
        );
    }

    #[test]
    fn the_real_limit_is_readable() {
        assert!(soft_limit().is_none_or(|n| n > 0));
    }

    /// #2714: `http` refuses a `--max-connections` the (injected) soft limit cannot carry, and starts one it can.
    #[test]
    fn http_refuses_a_value_the_limit_cannot_carry() {
        use crate::wire_http::parse_with_limit;
        let args = ["--listen", "127.0.0.1:1", "--max-connections", "100"];
        let e = format!(
            "{:#}",
            parse_with_limit(&args, Some(256)).expect_err("refused")
        );
        assert!(
            e.contains("--max-connections 100") && e.contains("256"),
            "{e}"
        );
        assert_eq!(
            parse_with_limit(&args, Some(1024)).unwrap().max_connections,
            100
        );
    }
}

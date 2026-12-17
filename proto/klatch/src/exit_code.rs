//! The exit code of a `klatch` command that failed (DESIGN 8.8). Only a lock timeout has a code of its own (#2972):
//! it is transient, so a caller may retry it. Every other failure is 1. A usage error never gets here (the argument
//! parser exits 2 itself), and a hook reports its failure in its output and exits 0.

/// A failure that retrying will not fix by itself.
const FAILED: u8 = 1;

/// The store stayed locked by another writer past the wait limit.
pub const LOCK_TIMEOUT: u8 = 5;

/// The code for `e`: the store's `Busy`, or `busy` as a gateway answered it over a socket (#2853), is the lock timeout.
pub fn of(e: &anyhow::Error) -> u8 {
    let local = matches!(
        e.downcast_ref::<crate::domain::Error>(),
        Some(crate::domain::Error::Busy(_))
    );
    let remote = matches!(
        e.downcast_ref::<crate::client::Error>(),
        Some(crate::client::Error::Api(a)) if a.code == "busy"
    );
    if local || remote {
        LOCK_TIMEOUT
    } else {
        FAILED
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::{ApiError, Error as ClientError};
    use crate::domain::Error;

    fn answered(code: &str) -> anyhow::Error {
        anyhow::Error::from(ClientError::Api(ApiError {
            code: code.into(),
            message: "database is locked".into(),
            refusals: Vec::new(),
        }))
    }

    #[test]
    fn a_busy_store_is_a_lock_timeout_also_under_context() {
        let e = anyhow::Error::from(Error::Busy("database is locked".into()));
        assert_eq!(of(&e), 5);
        assert_eq!(of(&e.context("posting")), 5);
    }

    #[test]
    fn a_busy_answer_from_the_gateway_is_a_lock_timeout() {
        assert_eq!(of(&answered("busy")), 5);
        assert_eq!(of(&answered("backend")), 1);
    }

    #[test]
    fn anything_else_is_a_plain_failure_whatever_its_text_says() {
        let refused = Error::Refused {
            rule: "r".into(),
            reason: "no".into(),
        };
        assert_eq!(of(&refused.into()), 1);
        assert_eq!(of(&Error::Backend("database is locked".into()).into()), 1);
        assert_eq!(of(&anyhow::anyhow!("database is locked")), 1);
    }
}

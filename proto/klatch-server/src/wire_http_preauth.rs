//! The pool of connections that have not authenticated, on the plain listener (#2401).
//!
//! A connection that sends nothing holds one of the `--max-connections` places until the head deadline (5 s). Without a
//! pool of its own, anyone who can reach the loopback port (`SECURITY.md`: any local user) could keep every place held
//! with a few silent connections per second and make every member's request a `503 busy`, with no credential involved.
//! The https listener bounds the same thing with its handshake pool (#1493, `tls_limits.rs`); this module gives the
//! plain listener the same pool, and the same type: [`Handshakes`] is reused as it is, with the same age rule (a
//! connection younger than half the head deadline is never closed to make room; an older one is, so a flood of silent
//! sockets is cleared one newcomer at a time and a member gets in once the flood is old).
//!
//! **What counts.** Every accepted connection takes a place in the pool when it is accepted, and gives it up when its
//! request head has been read (the moment [`serve_gated`](crate::wire_http::serve_gated) drops the ticket). Every route
//! checks the credential before it reads anything more from the peer (`authenticate` comes first in each handler), so a
//! connection that has sent a complete head waits on the server and not the other way round: it is no longer silent, and
//! from then on it counts only against the session cap. A connection over the pool is refused with the `503 busy` a full
//! server gives anyone.
//!
//! **The size is a default open to review** ([`MAX_POOL`]): a quarter of the session cap, at most 8. With the default cap of
//! 32 that is 8, so at least 24 places stay for connections that are past the head.
//!
//! **Not covered.** The webhook intake (`webhook.rs`) has a pool of its own (`loopback_pool.rs`, #2858). A peer that keeps
//! the pool full of fresh connections (opening one whenever one ends) still keeps newcomers out, as for the handshake
//! pool: this bounds what silent connections take from members already past the head, not denial of service by volume.

use crate::loopback::{Limits, Stream};
use crate::wire_http::{Shared, refuse_excess, serve_gated};
use std::time::Duration;

/// The most connections that may be in the pre-authentication pool at once (a default, open to review).
pub(crate) const MAX_POOL: usize = 8;

/// The pool for a session cap of `max_connections`: a quarter of it (at least one), at most [`MAX_POOL`].
pub(crate) fn pool_size(max_connections: usize) -> usize {
    (max_connections / 4).clamp(1, MAX_POOL)
}

/// The time a connection has to send its head: the limit of a request (5 s). A debug build with
/// `KLATCH_TEST_HEAD_DEADLINE_MS` set takes that many milliseconds instead (a release binary has no such knob: the
/// check is compiled out).
fn head_deadline() -> Duration {
    if cfg!(debug_assertions)
        && let Some(ms) = std::env::var("KLATCH_TEST_HEAD_DEADLINE_MS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
    {
        return Duration::from_millis(ms);
    }
    Limits::default().deadline
}

/// Serve one connection of the plain listener: it takes a place in the pre-authentication pool, or is refused `503 busy`.
pub(crate) fn serve(stream: Stream, shared: &Shared, max_connections: usize) {
    let limits = Limits {
        deadline: head_deadline(),
        ..Limits::default()
    };
    let pool = pool_size(max_connections);
    let ticket = shared
        .preauth
        .enter(&stream, pool, pool, limits.deadline / 2);
    match ticket {
        Some(ticket) => serve_gated(stream, shared, Some(ticket), limits),
        None => refuse_excess(stream),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pool_is_a_quarter_of_the_cap_between_one_and_the_default_maximum() {
        assert_eq!(pool_size(32), MAX_POOL);
        assert_eq!(pool_size(8), 2);
        assert_eq!(pool_size(1), 1);
        assert_eq!(pool_size(0), 1);
        assert_eq!(pool_size(10_000), MAX_POOL);
    }

    #[test]
    fn the_default_pool_leaves_most_of_the_default_cap_to_members() {
        let default_cap = 32;
        assert!(pool_size(default_cap) * 4 <= default_cap);
    }
}

//! The daemon's accept step (#2399, split from `daemon.rs` to keep it under the line cap). Generic over the
//! connection type so that it holds no socket type of its own.

use std::time::Duration;

/// How long the accept thread rests after an accept fails for a reason other than an empty queue (#2399).
pub(super) const ACCEPT_ERROR_PAUSE: Duration = Duration::from_millis(20);

/// The result of one accept, or `None` when there is none. An accept that fails for any reason but an empty queue (the
/// descriptor limit, an aborted connection) leaves the connection pending, so the poll would return at once and the
/// thread would spin; it rests briefly first, as `loopback::serve_concurrent` does (#2399). The accept and the rest are
/// passed in, so a test can drive the failure path.
pub(super) fn next_connection_with<T>(
    accept: impl FnOnce() -> std::io::Result<T>,
    pause: impl FnOnce(),
) -> Option<T> {
    match accept() {
        Ok(conn) => Some(conn),
        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => None,
        Err(_) => {
            pause();
            None
        }
    }
}

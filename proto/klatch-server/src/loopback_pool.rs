//! The pre-authentication pool of the webhook intake (#2858, R10; the same idea as #2401 for the plain listener and #1493
//! for the https handshake pool).
//!
//! `serve_pool` used to hand a connection to a worker only when a worker was free, so silent connections from another
//! local user each held a worker for the whole head deadline: with 4 workers, 20 silent sockets delayed a delivery by
//! about 5 deadlines, past the patience of `gh webhook forward`. Now one thread accepts every connection and gives it a
//! place in a [`Handshakes`] pool (the type of the other two pools, with the same age rule: a connection younger than half
//! the head deadline is never closed to make room, an older one is, and the newcomer is refused when every place is
//! younger). A place is given up when the request head has been read (the handler's `route` runs), as the plain
//! listener does. The pool is twice the workers: the ones being served and as many waiting for a worker.
//!
//! The head deadline runs from the accept, not from the moment a worker takes the connection: a connection that waited
//! for a worker has that much less time, and one whose deadline has passed is dropped without a read.
//!
//! **Not covered**, as for the other pools: a peer that keeps the pool full of fresh connections (opening one whenever
//! one ends) still keeps newcomers out; this bounds what silent connections cost, not denial of service by volume. All
//! loopback peers share one source address, so there is no per-source share here.
//!
//! This module names no socket type: the listener's `accept` is passed in, and a connection is the `Stream` alias.

use crate::loopback::{Handler, Head, Limits, Response, Stream};
use crate::tls_limits::{Handshakes, Ticket};
use std::io;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// How long a worker waits for a connection before it looks at the stop flag again.
const WAKE: Duration = Duration::from_millis(100);

/// How many connections may be waiting for their head at once, for `workers` workers.
pub(crate) fn pool_size(workers: usize) -> usize {
    workers.saturating_mul(2).max(1)
}

/// A handler that gives up the connection's place in the pool when its head has been read.
struct Gated<'h, 't, H> {
    inner: &'h mut H,
    ticket: Option<Ticket<'t>>,
}

impl<H: Handler> Handler for Gated<'_, '_, H> {
    fn route(&mut self, head: &Head) -> Result<(), Response> {
        // the head is complete: the peer is no longer silent
        self.ticket = None;
        self.inner.route(head)
    }
    fn handle(&mut self, request: crate::loopback::Request) -> Response {
        self.inner.handle(request)
    }
}

/// A connection with its place and the moment it was accepted.
type Waiting<'t> = (Stream, Ticket<'t>, Instant);

/// One worker: serve what the acceptor sends until it is gone or `stop` is set.
fn work<H: Handler>(
    inner: &mut H,
    rx: &Mutex<mpsc::Receiver<Waiting<'_>>>,
    (limits, stop): (&Limits, &AtomicBool),
    serve: fn(&mut Stream, &Limits, &mut dyn Handler),
) {
    while !stop.load(Ordering::SeqCst) {
        let next = rx
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .recv_timeout(WAKE);
        match next {
            Ok((mut stream, ticket, accepted)) => {
                let Some(left) = limits.deadline.checked_sub(accepted.elapsed()) else {
                    continue;
                };
                let limits = Limits {
                    deadline: left,
                    ..*limits
                };
                serve(
                    &mut stream,
                    &limits,
                    &mut Gated {
                        inner,
                        ticket: Some(ticket),
                    },
                );
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// Accept connections with `accept` until `stop` is set; serve each, at most one per handler at a time, under `limits`.
pub(crate) fn run<H: Handler + Send>(
    accept: impl Fn() -> io::Result<Stream>,
    (limits, stop): (&Limits, &AtomicBool),
    handlers: Vec<H>,
    serve: fn(&mut Stream, &Limits, &mut dyn Handler),
) {
    let cap = pool_size(handlers.len());
    let pool = Handshakes::default();
    let (tx, rx) = mpsc::channel::<Waiting<'_>>();
    let rx = Mutex::new(rx);
    std::thread::scope(|scope| {
        for mut handler in handlers {
            let rx = &rx;
            scope.spawn(move || work(&mut handler, rx, (limits, stop), serve));
        }
        while !stop.load(Ordering::SeqCst) {
            match accept() {
                Ok(stream) => {
                    if stream.set_nonblocking(false).is_err() {
                        continue;
                    }
                    match pool.enter(&stream, cap, cap, limits.deadline / 2) {
                        Some(ticket) => {
                            let _ = tx.send((stream, ticket, Instant::now()));
                        }
                        // over the pool, and nothing in it old enough to close: the connection is closed
                        None => {
                            let _ = stream.shutdown(std::net::Shutdown::Both);
                        }
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => std::thread::sleep(Duration::from_millis(20)),
            }
        }
        drop(tx);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pool_is_twice_the_workers_and_never_empty() {
        assert_eq!(pool_size(4), 8);
        assert_eq!(pool_size(1), 2);
        assert_eq!(pool_size(0), 1);
    }
}

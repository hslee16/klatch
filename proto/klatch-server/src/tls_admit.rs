//! What decides, before a client has shown a certificate, whether its connection is kept (#1493): the key a source address
//! is counted under, the places of established sessions (apart from the handshake pool of `tls_limits.rs`), and the one
//! log line that says connections were refused.
//!
//! **The source key.** An IPv4 address is counted as itself (a /32). An IPv6 address is counted by its first 64 bits (a
//! /64): a host or a site is given a whole /64, so counting each /128 would let one machine hold as many places as it has
//! addresses. An IPv4-mapped IPv6 address (`::ffff:a.b.c.d`) is counted as the IPv4 address it carries, so a dual-stack
//! listener cannot be used to count one host twice. A NAT64 address (64:ff9b::/96) is counted as the IPv4 address it carries,
//! under a key of its own kind (#1632). The table that counts keys lives in `tls_limits.rs`.
//!
//! **Sessions.** The number of connections that finished the handshake is capped at `--max-connections`. A connection still
//! in the handshake is not counted here, so a flood of silent sockets cannot take the place of a client that has a
//! certificate; a connection past the cap is closed, as the cap has always closed it.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// The address a connection is counted under (see the module doc).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SourceKey {
    V4([u8; 4]),
    V6Net([u8; 8]),
    /// A client behind a NAT64 gateway (64:ff9b::/96), by the IPv4 address in the address (#1632).
    Nat64([u8; 4]),
}

impl SourceKey {
    /// Known limit (#1632, owner decision 2026-12-03): a link-local fe80::/64 peer is keyed by its /64 without its scope
    /// id (the peer octets carry none), so link-local peers on different interfaces share one key. Left as it is,
    /// because link-local serving is not the exposed deployment; revisit if remote transports ship. See SECURITY.md.
    ///
    /// The key of an address given as 16 octets (an IPv4 address in its IPv4-mapped IPv6 form, as
    /// `loopback::peer_octets` gives it).
    pub fn of(o: [u8; 16]) -> SourceKey {
        if o[..12] == [0x00, 0x64, 0xff, 0x9b, 0, 0, 0, 0, 0, 0, 0, 0] {
            SourceKey::Nat64([o[12], o[13], o[14], o[15]])
        } else if o[..10] == [0; 10] && o[10] == 0xff && o[11] == 0xff {
            SourceKey::V4([o[12], o[13], o[14], o[15]])
        } else {
            SourceKey::V6Net([o[0], o[1], o[2], o[3], o[4], o[5], o[6], o[7]])
        }
    }
}

/// The places of connections that finished the handshake.
pub struct SessionSlots {
    max: usize,
    open: AtomicUsize,
}

/// A place among the sessions; giving it up (the end of the connection, or an unwind) frees it.
pub struct Session<'a>(&'a SessionSlots);

impl Drop for Session<'_> {
    fn drop(&mut self) {
        self.0.open.fetch_sub(1, Ordering::SeqCst);
    }
}

impl SessionSlots {
    pub fn new(max: usize) -> SessionSlots {
        SessionSlots {
            max,
            open: AtomicUsize::new(0),
        }
    }

    /// A place, or `None` when `max` sessions are open.
    pub fn claim(&self) -> Option<Session<'_>> {
        let mut n = self.open.load(Ordering::SeqCst);
        loop {
            if n >= self.max {
                return None;
            }
            match self
                .open
                .compare_exchange(n, n + 1, Ordering::SeqCst, Ordering::SeqCst)
            {
                Ok(_) => return Some(Session(self)),
                Err(now) => n = now,
            }
        }
    }

    #[cfg(test)]
    pub fn open(&self) -> usize {
        self.open.load(Ordering::SeqCst)
    }
}

/// The most refusals that may be in progress at once (#1632).
pub const MAX_REFUSAL_THREADS: usize = 32;

/// How often the refusals are summarised in the log.
const EVERY: Duration = Duration::from_secs(10);

/// Connections refused before the handshake (the pool full, or a source at its share), counted, and said at most once
/// every ten seconds as one line with a count and no address: a flood must not become a flood of log lines, and an
/// address in a log line is something the operator did not ask to keep.
#[derive(Default)]
pub struct Refusals {
    unsaid: AtomicU64,
    total: AtomicU64,
    /// Refusals being noted right now (a blocked stderr holds one), capped by `MAX_REFUSAL_THREADS`.
    in_flight: AtomicUsize,
    last: Mutex<Option<Instant>>,
}

impl Refusals {
    /// Every refusal since the start (the log line summarises, this does not).
    #[cfg(test)]
    pub fn total(&self) -> u64 {
        self.total.load(Ordering::SeqCst)
    }

    pub fn note(&self) {
        self.note_capped(MAX_REFUSAL_THREADS, Instant::now(), &mut std::io::stderr());
    }

    /// [`Refusals::note_at`], unless `cap` refusals are already in progress; returns whether it was noted.
    /// Over the cap the peer is simply closed: no line, no count, no wait. Sessions are never counted here.
    fn note_capped(&self, cap: usize, now: Instant, out: &mut dyn std::io::Write) -> bool {
        if self.in_flight.fetch_add(1, Ordering::SeqCst) >= cap {
            self.in_flight.fetch_sub(1, Ordering::SeqCst);
            return false;
        }
        struct Place<'a>(&'a AtomicUsize);
        impl Drop for Place<'_> {
            fn drop(&mut self) {
                self.0.fetch_sub(1, Ordering::SeqCst);
            }
        }
        let _place = Place(&self.in_flight);
        self.note_at(now, out);
        true
    }

    fn note_at(&self, now: Instant, out: &mut dyn std::io::Write) {
        self.unsaid.fetch_add(1, Ordering::SeqCst);
        self.total.fetch_add(1, Ordering::SeqCst);
        let n = {
            let mut last = self.last.lock().unwrap_or_else(|e| e.into_inner());
            if last.is_some_and(|t| now.saturating_duration_since(t) < EVERY) {
                return;
            }
            *last = Some(now);
            self.unsaid.swap(0, Ordering::SeqCst)
        };
        // outside the lock: a stderr that blocks holds this thread only, not every later refusal at the mutex (#1632)
        let _ = writeln!(
            out,
            "klatch-server: https: {n} connection(s) refused before the handshake (handshake pool full or a source address at its share); at most one such line every {} seconds",
            EVERY.as_secs()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An IPv4 address in the form the key is made from.
    fn v4(a: u8, b: u8, c: u8, d: u8) -> [u8; 16] {
        let mut o = [0u8; 16];
        o[10] = 0xff;
        o[11] = 0xff;
        o[12..].copy_from_slice(&[a, b, c, d]);
        o
    }

    /// An IPv6 address from its first four groups and last group (`2001:db8:g2:g3::last`-like).
    fn v6(g: [u16; 4], last: u16) -> [u8; 16] {
        let mut o = [0u8; 16];
        for (i, x) in g.iter().enumerate() {
            o[2 * i..2 * i + 2].copy_from_slice(&x.to_be_bytes());
        }
        o[14..].copy_from_slice(&last.to_be_bytes());
        o
    }

    #[test]
    fn an_ipv4_address_is_its_own_key_and_an_ipv6_address_is_counted_by_its_64() {
        let a = SourceKey::of(v4(192, 0, 2, 1));
        assert_eq!(a, SourceKey::of(v4(192, 0, 2, 1)));
        assert_ne!(a, SourceKey::of(v4(192, 0, 2, 2)));
        let x = SourceKey::of(v6([0x2001, 0xdb8, 1, 2], 1));
        let mut same = v6([0x2001, 0xdb8, 1, 2], 0xffff);
        same[8..14].copy_from_slice(&[0xff; 6]);
        assert_eq!(x, SourceKey::of(same), "one /64 is one source");
        assert_ne!(x, SourceKey::of(v6([0x2001, 0xdb8, 1, 3], 1)));
        assert_ne!(a, x);
    }

    #[test]
    fn an_ipv4_mapped_address_is_the_ipv4_address_and_a_v6_one_that_only_looks_like_it_is_not() {
        assert_eq!(
            SourceKey::of(v4(192, 0, 2, 1)),
            SourceKey::V4([192, 0, 2, 1])
        );
        // the same low 32 bits under another prefix are an IPv6 network
        let mut o = v4(192, 0, 2, 1);
        o[0] = 1;
        assert!(matches!(SourceKey::of(o), SourceKey::V6Net(_)));
    }

    /// An address under the NAT64 well-known prefix 64:ff9b::/96 carrying an IPv4 address in its last 32 bits (#1632).
    fn nat64(a: u8, b: u8, c: u8, d: u8) -> [u8; 16] {
        let mut o = [0u8; 16];
        o[..4].copy_from_slice(&[0x00, 0x64, 0xff, 0x9b]);
        o[12..].copy_from_slice(&[a, b, c, d]);
        o
    }

    /// #1632 (3a): clients behind one NAT64 gateway are told apart by the IPv4 address in the address, not lumped under
    /// the gateway's /64; the key is its own kind, so it never meets a native IPv4 or IPv6 source.
    #[test]
    fn a_nat64_address_is_keyed_by_the_ipv4_address_it_carries() {
        let a = SourceKey::of(nat64(192, 0, 2, 1));
        assert_eq!(a, SourceKey::of(nat64(192, 0, 2, 1)));
        assert_ne!(
            a,
            SourceKey::of(nat64(192, 0, 2, 2)),
            "two clients, one key"
        );
        assert_eq!(a, SourceKey::Nat64([192, 0, 2, 1]));
        assert_ne!(
            a,
            SourceKey::of(v4(192, 0, 2, 1)),
            "not a native IPv4 source"
        );
        // the prefix is a /96: other bits set make it an ordinary IPv6 address
        let mut o = nat64(192, 0, 2, 1);
        o[8] = 1;
        assert!(matches!(SourceKey::of(o), SourceKey::V6Net(_)));
        let mut o = nat64(192, 0, 2, 1);
        o[3] = 0x9c;
        assert!(matches!(SourceKey::of(o), SourceKey::V6Net(_)));
        // an ordinary IPv6 and IPv4 source keep their keys
        assert_eq!(
            SourceKey::of(v6([0x2001, 0xdb8, 1, 2], 1)),
            SourceKey::V6Net([0x20, 0x01, 0x0d, 0xb8, 0, 1, 0, 2])
        );
        assert_eq!(SourceKey::of(v4(10, 0, 0, 1)), SourceKey::V4([10, 0, 0, 1]));
    }

    /// #1632 (4b): a refusal past the cap on refusals in progress is closed with no log line and is not counted; the
    /// refusals under the cap behave as before. The probe stands in for a stderr that blocks: while it is in `write`, the
    /// refusing thread holds its place, and each nested call is another refused peer arriving meanwhile.
    #[test]
    fn refusals_past_the_cap_in_progress_are_closed_without_a_line_or_a_count() {
        struct Nest<'a> {
            r: &'a Refusals,
            cap: usize,
            depth: u32,
            fired: bool,
            seen: &'a std::cell::RefCell<Vec<bool>>,
            lines: &'a std::cell::Cell<usize>,
        }
        impl std::io::Write for Nest<'_> {
            fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                // `writeln!` reaches `write` in several pieces: one line, one nested arrival
                if self.fired {
                    return Ok(b.len());
                }
                self.fired = true;
                self.lines.set(self.lines.get() + 1);
                if self.depth < 4 {
                    let mut inner = Nest {
                        depth: self.depth + 1,
                        fired: false,
                        r: self.r,
                        seen: self.seen,
                        lines: self.lines,
                        cap: self.cap,
                    };
                    // a later time each, so the interval never hides the line
                    let now = Instant::now() + EVERY * (self.depth + 1);
                    let admitted = self.r.note_capped(self.cap, now, &mut inner);
                    self.seen.borrow_mut().push(admitted);
                }
                Ok(b.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let r = Refusals::default();
        let seen = std::cell::RefCell::new(Vec::new());
        let lines = std::cell::Cell::new(0);
        let mut out = Nest {
            r: &r,
            cap: 2,
            depth: 0,
            fired: false,
            seen: &seen,
            lines: &lines,
        };
        assert!(r.note_capped(2, Instant::now(), &mut out));
        // the outer call holds place 1, the first nested one place 2, the next is over the cap and ends the chain
        assert_eq!(*seen.borrow(), vec![false, true], "innermost first");
        assert_eq!(lines.get(), 2, "the refusal over the cap wrote a line");
        assert_eq!(r.total(), 2, "the refusal over the cap was counted");
        // every place was given back
        assert!(r.note_capped(2, Instant::now() + EVERY * 9, &mut Vec::new()));
        assert_eq!(r.total(), 3);
    }

    #[test]
    fn the_cap_on_refusal_threads_is_a_few_dozen() {
        assert_eq!(MAX_REFUSAL_THREADS, 32);
    }

    #[test]
    fn sessions_are_capped_and_a_place_is_given_back_when_dropped() {
        let slots = SessionSlots::new(2);
        let a = slots.claim().unwrap();
        let _b = slots.claim().unwrap();
        assert!(slots.claim().is_none());
        drop(a);
        assert_eq!(slots.open(), 1);
        let _c = slots.claim().expect("the place came back");
        assert!(slots.claim().is_none());
        // a panic gives the place back too
        let slots = SessionSlots::new(1);
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _s = slots.claim().unwrap();
            panic!("inside a session");
        }));
        assert!(r.is_err());
        assert_eq!(slots.open(), 0);
    }

    #[test]
    fn refusals_are_summarised_once_per_interval_without_an_address() {
        let r = Refusals::default();
        let t0 = Instant::now();
        let mut out = Vec::new();
        for _ in 0..1000 {
            r.note_at(t0, &mut out);
        }
        let text = String::from_utf8(out.clone()).unwrap();
        assert_eq!(text.lines().count(), 1, "a flood made {text:?}");
        assert!(!text.contains("127.") && !text.contains("::"), "{text}");
        r.note_at(t0 + EVERY, &mut out);
        let text = String::from_utf8(out).unwrap();
        assert_eq!(text.lines().count(), 2);
        assert!(text.lines().next().unwrap().contains(": 1 connection"));
        assert!(text.lines().nth(1).unwrap().contains(": 1000 connection"));
    }

    /// #1632: the line goes to stderr outside the mutex, so a blocked stderr cannot hold every later refusal at the lock.
    #[test]
    fn the_log_line_is_written_without_holding_the_lock() {
        struct Probe<'a>(&'a Refusals, bool);
        impl std::io::Write for Probe<'_> {
            fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                self.1 = self.0.last.try_lock().is_ok();
                Ok(b.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let r = Refusals::default();
        let mut probe = Probe(&r, false);
        r.note_at(Instant::now(), &mut probe);
        assert!(probe.1, "the mutex was held during the write");
    }
}

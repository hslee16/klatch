//! A read of a connection that is never left to sleep for good (#2579).
//!
//! On macOS a peer's half-close (`shutdown` of its write side, what both shipped socket clients do when they close) can
//! fail to wake a `recv` that is blocked on the other end: the end of file is set on the socket and the reader sleeps on.
//! Seen on Darwin 27.2 with two ends of a socket pair and no klatch code. The daemon's session then never learnt that
//! its input had ended, so it kept its connection slot and sent heartbeats for as long as the peer went on reading.
//! A new `recv` does see the end, so the session's reads have a short socket timeout and are made again when it passes.
//! This limits one sleep, not the connection: one that has spoken is still never closed for silence.

use std::io::{self, BufReader, Read};
use std::time::Duration;

/// The longest one read of a session's input sleeps. The socket's read timeout is set to this.
pub(super) const RECHECK: Duration = Duration::from_millis(500);

/// Whether a read or a write failed only because the socket's timeout passed.
pub(super) fn timed_out(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
    )
}

/// Setting a socket's timeout, where a peer that has already closed is no failure (#2584). macOS refuses every option on
/// a socket that is shut both ways (EINVAL, as in #1150), while what the peer wrote before closing still waits to be
/// read. A read of such a socket cannot sleep and a write to it fails at once, so neither needs the timeout.
pub(super) fn unless_gone(set: io::Result<()>) -> io::Result<()> {
    match set {
        Err(e) if e.raw_os_error() == Some(libc::EINVAL) => Ok(()),
        other => other,
    }
}

/// Reads again when the socket's timeout passes with nothing to read; everything else comes through.
pub(super) struct Recheck<R>(R);

impl<R: Read> Read for Recheck<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            match self.0.read(buf) {
                Err(e) if timed_out(&e) => {}
                other => return other,
            }
        }
    }
}

/// What a session reads from: `S` behind the reader that took the first line, behind the recheck.
pub(super) type Rechecked<S> = BufReader<Recheck<BufReader<S>>>;

/// Go on reading from `first`, which keeps whatever it had already taken from the socket.
pub(super) fn rechecked<S: Read>(first: BufReader<S>) -> Rechecked<S> {
    BufReader::new(Recheck(first))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::io::BufRead;

    /// A socket that gives these answers, in order, and then the end.
    struct Answers(VecDeque<io::Result<&'static [u8]>>);

    impl Read for Answers {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let bytes = self.0.pop_front().unwrap_or(Ok(b""))?;
            buf[..bytes.len()].copy_from_slice(bytes);
            Ok(bytes.len())
        }
    }

    fn reader(answers: Vec<io::Result<&'static [u8]>>) -> Rechecked<Answers> {
        rechecked(BufReader::new(Answers(answers.into())))
    }

    #[test]
    fn a_timeout_is_not_the_end_of_the_input_and_the_read_is_made_again() {
        let mut r = reader(vec![
            Ok(b"one"),
            Err(io::ErrorKind::WouldBlock.into()),
            Err(io::ErrorKind::TimedOut.into()),
            Ok(b" line\n"),
            Err(io::ErrorKind::WouldBlock.into()),
        ]);
        let mut all = Vec::new();
        r.read_until(b'\n', &mut all).unwrap();
        assert_eq!(all, b"one line\n");
        assert_eq!(r.read_until(b'\n', &mut all).unwrap(), 0, "the end");
    }

    #[test]
    fn another_failure_comes_through() {
        let mut r = reader(vec![Err(io::ErrorKind::ConnectionReset.into())]);
        let e = r.fill_buf().unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::ConnectionReset);
    }

    #[test]
    fn what_the_first_reader_had_taken_is_not_lost() {
        let mut first = BufReader::new(Answers(vec![Ok(&b"a\nb\n"[..])].into()));
        let mut line = String::new();
        first.read_line(&mut line).unwrap();
        let mut rest = String::new();
        rechecked(first).read_to_string(&mut rest).unwrap();
        assert_eq!((line.as_str(), rest.as_str()), ("a\n", "b\n"));
    }
}

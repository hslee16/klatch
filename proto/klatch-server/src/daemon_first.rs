//! The first line of a daemon connection, read against one deadline (#2400).
//!
//! A socket read timeout restarts on every read, so a peer that sends a byte just inside it each time holds a
//! connection slot for as long as it likes. The first frame instead gets one deadline, fixed when the frame starts, and
//! the socket's timeout is set to the time left before each read, as `loopback::read_some` does for the HTTP head.

use serde_json::Value;
use std::io::{self, BufRead, BufReader};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

/// The first line of a connection: at most `cap` bytes up to and including the newline. `None` when the peer closed
/// before sending anything; `InvalidData` when the line is longer than `cap`. `before_read` runs before every read of
/// the reader and may fail it (the deadline).
pub(super) fn first_line(
    reader: &mut impl BufRead,
    cap: usize,
    mut before_read: impl FnMut() -> io::Result<()>,
) -> io::Result<Option<Vec<u8>>> {
    let mut line = Vec::new();
    // one byte past the cap is read, so that an over-long line is told from one that is exactly the cap
    while line.len() <= cap {
        before_read()?;
        let chunk = match reader.fill_buf() {
            Ok(c) => c,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if chunk.is_empty() {
            break;
        }
        let room = cap + 1 - line.len();
        let end = chunk.iter().take(room).position(|b| *b == b'\n');
        let n = end.map_or(chunk.len().min(room), |i| i + 1);
        line.extend_from_slice(&chunk[..n]);
        reader.consume(n);
        if end.is_some() {
            break;
        }
    }
    if line.is_empty() {
        return Ok(None);
    }
    if line.len() > cap && line.last() != Some(&b'\n') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "a frame is over the size limit",
        ));
    }
    Ok(Some(line))
}

/// `first_line` of a connection, which must be complete `window` after this call: the socket's read timeout is the time
/// left before each read, and a frame still incomplete at the deadline fails as `TimedOut`.
pub(super) fn first_line_within(
    reader: &mut BufReader<UnixStream>,
    window: Duration,
    cap: usize,
) -> io::Result<Option<Vec<u8>>> {
    let deadline = Instant::now() + window;
    let stream = reader.get_ref().try_clone()?;
    first_line(reader, cap, || {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        super::unless_gone(stream.set_read_timeout(Some(left)))
    })
}

/// What a first request asked for.
pub(super) enum First {
    /// An `identify` request.
    Identify { id: String, params: Value },
    /// A `stats_scope` request (#3067): one answer and no session.
    Stats { id: String, params: Value },
    /// Anything else: an ordinary first request of the session.
    Other,
}

pub(super) fn classify(line: &[u8]) -> First {
    let Ok(v) = serde_json::from_slice::<Value>(line) else {
        return First::Other;
    };
    let (true, Some(id)) = (v["type"] == "request", v["id"].as_str()) else {
        return First::Other;
    };
    let (id, params) = (id.to_string(), v["params"].clone());
    match v["method"].as_str() {
        Some("identify") => First::Identify { id, params },
        Some("stats_scope") => First::Stats { id, params },
        _ => First::Other,
    }
}

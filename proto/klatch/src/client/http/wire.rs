//! The parts of the HTTP transport that touch no socket: the server url, a header value, what an answer to a post
//! means, a reply's head and lines, and the events of the stream.

use super::POST_ATTEMPTS;
use serde_json::Value;
use std::collections::HashMap;
use std::io::{self, BufRead, Read};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};

/// The longest line of a reply that is accepted: a frame is far smaller, and a peer that never ends a line is not served.
const MAX_LINE: u64 = 4 * 1024 * 1024;
/// A loopback server address from a url, or why it is not one. Pure: nothing is resolved and nothing connects.
pub(super) fn parse_url(url: &str) -> std::result::Result<SocketAddr, String> {
    let refuse = || {
        format!(
            "the url is http://127.0.0.1:PORT (plain http, loopback address only, no path or credentials), not {url:?}"
        )
    };
    let rest = url.strip_prefix("http://").ok_or_else(refuse)?;
    let rest = rest.strip_suffix('/').unwrap_or(rest);
    let (host, port) = if let Some(inner) = rest.strip_prefix('[') {
        let (h, p) = inner.split_once("]:").ok_or_else(refuse)?;
        (format!("[{h}]"), p)
    } else {
        let (h, p) = rest.rsplit_once(':').ok_or_else(refuse)?;
        (h.to_string(), p)
    };
    if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
        return Err(refuse());
    }
    let port: u16 = port.parse().map_err(|_| refuse())?;
    if port == 0 {
        return Err(refuse());
    }
    let ip = match host.as_str() {
        "127.0.0.1" | "localhost" => Ipv4Addr::LOCALHOST.into(),
        "[::1]" => Ipv6Addr::LOCALHOST.into(),
        _ => return Err(refuse()),
    };
    Ok(SocketAddr::new(ip, port))
}

/// A header value that cannot split a request: visible ASCII only, no space, not empty.
pub(super) fn header_safe(v: &str) -> bool {
    !v.is_empty() && v.bytes().all(|b| b.is_ascii_graphic())
}

/// What one answer to a post means: taken, to be tried again (a full inbox, while attempts are left), or refused.
pub(super) enum PostStep {
    Done,
    Retry,
    Refused(u16),
}

pub(super) fn post_step(status: u16, attempt: u32) -> PostStep {
    match status {
        202 => PostStep::Done,
        429 if attempt + 1 < POST_ATTEMPTS => PostStep::Retry,
        other => PostStep::Refused(other),
    }
}

/// The status and the headers (names lower-cased) of a reply.
pub(super) fn read_head<R: BufRead>(r: &mut R) -> io::Result<(u16, HashMap<String, String>)> {
    let line = read_line(r)?.ok_or(io::ErrorKind::UnexpectedEof)?;
    let status = line
        .split(' ')
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "not an http reply"))?;
    let mut headers = HashMap::new();
    loop {
        let h = read_line(r)?.ok_or(io::ErrorKind::UnexpectedEof)?;
        if h.is_empty() {
            return Ok((status, headers));
        }
        if let Some((n, v)) = h.split_once(':') {
            headers.insert(n.to_ascii_lowercase(), v.trim().to_string());
        }
    }
}

/// One line without its line end, at most `MAX_LINE` bytes; `None` at the end of the stream.
pub(super) fn read_line<R: BufRead>(r: &mut R) -> io::Result<Option<String>> {
    let mut buf = Vec::new();
    let n = r.by_ref().take(MAX_LINE + 1).read_until(b'\n', &mut buf)?;
    if n == 0 {
        return Ok(None);
    }
    if buf.last() != Some(&b'\n') {
        return if n as u64 > MAX_LINE {
            Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "a line is too long",
            ))
        } else {
            Ok(None) // the stream ended inside a line: that line was never finished
        };
    }
    while matches!(buf.last(), Some(b'\n' | b'\r')) {
        buf.pop();
    }
    Ok(Some(String::from_utf8_lossy(&buf).into_owned()))
}

/// Fold one stream line into the event being built: the event (its `data:` lines joined) when a blank line ends one that
/// has data, else `None`. A comment (heartbeat), `event:`, `id:` and `retry:` lines carry nothing the frame does not.
pub(super) fn take_event(data: &mut Vec<String>, line: &str) -> Option<String> {
    if line.is_empty() {
        return (!data.is_empty()).then(|| data.join("\n"));
    }
    if let Some(d) = line.strip_prefix("data:") {
        data.push(d.strip_prefix(' ').unwrap_or(d).to_string());
    }
    None
}

pub(super) fn is_hello(data: &str) -> bool {
    serde_json::from_str::<Value>(data).is_ok_and(|f| f["type"] == "hello")
}

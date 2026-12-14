//! The pool of connections that have not authenticated, on the plain listener (#2401, as the https handshake pool is
//! #1493): silent connections fill a small pool of their own and cannot take the session cap from members. The servers
//! of these tests run with `KLATCH_TEST_HEAD_DEADLINE_MS` (a debug-build knob), so a silent connection lasts 1 s and the
//! minimum age before it may be closed for a newcomer is half of that.

mod tls_common;

use std::io::Read;
use std::net::TcpStream;
use std::time::Duration;
use tls_common::wire::*;
use tls_common::ws::*;

/// `--max-connections 8` gives a pool of 2 (a quarter of the cap).
const CAP: &str = "8";
const POOL: usize = 2;
const DEADLINE_MS: &str = "1000";

fn rig() -> PlainRig {
    plain_server_env(
        &["--max-connections", CAP],
        &[("KLATCH_TEST_HEAD_DEADLINE_MS", DEADLINE_MS)],
    )
}

fn silent(rig: &PlainRig) -> TcpStream {
    TcpStream::connect(rig.server.addr).expect("connect")
}

/// What the server says to a connection that has sent nothing, within `wait`: `Some(text)` when it answered or closed,
/// `None` when it is still held open and silent.
fn heard_within(c: &mut TcpStream, wait: Duration) -> Option<String> {
    c.set_read_timeout(Some(wait)).unwrap();
    let mut buf = [0u8; 256];
    match c.read(&mut buf) {
        Ok(n) => Some(String::from_utf8_lossy(&buf[..n]).into_owned()),
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
            ) =>
        {
            None
        }
        Err(_) => Some(String::new()),
    }
}

fn member_status(rig: &PlainRig) -> u16 {
    let bearer = format!("Bearer {}", rig.tokens[0]);
    status_of(
        &rig.net,
        ("GET", "/v1/stream"),
        &[("X-Klatch-Member", "alice"), ("Authorization", &bearer)],
        b"",
    )
}

#[test]
fn a_silent_connection_beyond_the_pool_is_refused_busy() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let rig = rig();
    let mut held: Vec<TcpStream> = (0..POOL).map(|_| silent(&rig)).collect();
    std::thread::sleep(Duration::from_millis(100));
    let mut extra = silent(&rig);
    let said = heard_within(&mut extra, Duration::from_millis(400)).expect("refused at once");
    assert!(said.starts_with("HTTP/1.1 503"), "{said:?}");
    for c in &mut held {
        assert!(
            heard_within(c, Duration::from_millis(50)).is_none(),
            "a held connection is left alone"
        );
    }
}

#[test]
fn a_member_gets_in_while_silent_connections_fill_the_pool_once_they_are_old_enough() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let rig = rig();
    let _held: Vec<TcpStream> = (0..POOL).map(|_| silent(&rig)).collect();
    // the pool is full of young connections: not even a member may push one out
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(member_status(&rig), 503);
    // older than the minimum age, the oldest gives way and the member is served on a free session slot
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(member_status(&rig), 200);
}

#[test]
fn a_silent_connection_that_times_out_frees_its_place() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let rig = rig();
    let mut held: Vec<TcpStream> = (0..POOL).map(|_| silent(&rig)).collect();
    for c in &mut held {
        let said = heard_within(c, Duration::from_millis(3000));
        assert!(said.is_some(), "the server ends a silent connection");
    }
    // the places are free: the pool takes POOL silent connections again and refuses only the one after them
    let mut again: Vec<TcpStream> = (0..POOL).map(|_| silent(&rig)).collect();
    for c in &mut again {
        assert!(heard_within(c, Duration::from_millis(100)).is_none());
    }
    let mut over = silent(&rig);
    assert!(heard_within(&mut over, Duration::from_millis(150)).is_some());
}

#[test]
fn an_authenticated_connection_is_no_longer_counted_in_the_pool() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let rig = rig();
    let _streams: Vec<Sse> = (0..POOL)
        .map(|_| Sse::open(&rig.net, "alice", &rig.tokens[0]))
        .collect();
    // were the streams still counted, these silent connections (younger than the minimum age) would be refused
    let mut silents: Vec<TcpStream> = (0..POOL).map(|_| silent(&rig)).collect();
    for c in &mut silents {
        assert!(
            heard_within(c, Duration::from_millis(300)).is_none(),
            "the pool is free for silent connections"
        );
    }
}

/// #2858 R10: after a 401 the server drains what the client keeps sending only briefly (about 100 ms or 64 KiB), so a
/// client that never stops sending cannot hold a session slot for the old second.
#[test]
fn a_client_that_keeps_sending_after_a_401_is_cut_off_quickly() {
    use std::io::Write;
    let rig = rig();
    let mut c = silent(&rig);
    c.write_all(b"GET /v1/stream HTTP/1.1\r\nHost: x\r\n\r\n")
        .unwrap();
    c.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    let mut buf = [0u8; 512];
    let n = c.read(&mut buf).unwrap();
    assert!(String::from_utf8_lossy(&buf[..n]).contains("401"));
    let start = std::time::Instant::now();
    // keep sending a trickle: each gap is under the server's read timeout, so only the overall bound ends the drain
    let cut = loop {
        if c.write_all(&[b'x'; 64]).is_err() || c.flush().is_err() {
            break true;
        }
        if start.elapsed() > Duration::from_secs(3) {
            break false;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(cut, "the server still drained after 3 s");
    assert!(
        start.elapsed() < Duration::from_millis(600),
        "cut off after {:?}",
        start.elapsed()
    );
}

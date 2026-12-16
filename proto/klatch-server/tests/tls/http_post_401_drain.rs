//! After a 401 the plain listener drains what the client keeps sending only briefly (#2858). Its own test file: the rigs
//! set process-wide environment variables, so a rig must not share a process with another rig's setup.

use crate::tls_common;

use std::io::Read;
use std::net::TcpStream;
use std::time::Duration;
use tls_common::ws::*;

/// #2858 R10: after a 401 the server drains what the client keeps sending only briefly (about 100 ms or 64 KiB), so a
/// client that never stops sending cannot hold a session slot for the old second.
#[test]
fn a_client_that_keeps_sending_after_a_401_is_cut_off_quickly() {
    use std::io::Write;
    let rig = plain_server_env(&[], &[]);
    let mut c = TcpStream::connect(rig.server.addr).expect("connect");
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

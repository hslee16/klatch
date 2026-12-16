//! Replay against the mutual TLS listener (#2267), on loopback with throwaway certificates (`tls_common`). Two things
//! are shown. First, a recording of a whole client-to-server byte stream (the handshake with its client certificate
//! and the encrypted request after it) sent again to the listener on a new connection does nothing: the new
//! handshake has a new server random, the recorded `CertificateVerify` signs the old transcript, so the handshake
//! fails and the request inside is never read. Second, no resumption: the listener sends no tickets and keeps no
//! session cache (`src/tls.rs`), so a client that would resume, or send 0-RTT early data, still gets a full handshake
//! with the whole certificate check, for TLS 1.3 and TLS 1.2. Not covered: a replay of the plaintext that the TLS
//! layer carries once the handshake is genuine (see `mcp_http.rs` and SECURITY.md, Replay).

use crate::tls_common;

use serde_json::json;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tls_common::wire::*;
use tls_common::*;

/// A one-connection recording proxy: what the client sends is kept, and passed on to `to`.
struct Tap {
    addr: SocketAddr,
    seen: Arc<Mutex<Vec<u8>>>,
}

fn tap(to: SocketAddr) -> Tap {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let kept = seen.clone();
    std::thread::spawn(move || {
        let Ok((client, _)) = listener.accept() else {
            return;
        };
        let server = TcpStream::connect(to).unwrap();
        let (mut c_read, mut s_write) = (client.try_clone().unwrap(), server.try_clone().unwrap());
        let up = std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while let Ok(n) = c_read.read(&mut buf) {
                if n == 0 {
                    break;
                }
                kept.lock().unwrap().extend_from_slice(&buf[..n]);
                if s_write.write_all(&buf[..n]).is_err() {
                    break;
                }
            }
            let _ = s_write.shutdown(std::net::Shutdown::Write);
        });
        let (mut s_read, mut c_write) = (server, client);
        let mut buf = [0u8; 4096];
        while let Ok(n) = s_read.read(&mut buf) {
            if n == 0 || c_write.write_all(&buf[..n]).is_err() {
                break;
            }
        }
        let _ = c_write.shutdown(std::net::Shutdown::Write);
        let _ = up.join();
    });
    Tap { addr, seen }
}

fn mcp_call(net: &Net, token: &str, tool: &str, args: serde_json::Value) -> (u16, String) {
    let body = json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
        "params":{"name":tool,"arguments":args}})
    .to_string();
    let bearer = format!("Bearer {token}");
    let conn = net.request(
        ("POST", "/mcp"),
        &[
            ("X-Klatch-Member", "alice"),
            ("Authorization", bearer.as_str()),
            ("Content-Type", "application/json"),
            ("Accept", "application/json, text/event-stream"),
        ],
        body.as_bytes(),
    );
    let mut r = std::io::BufReader::new(conn);
    let (status, _) = read_head(&mut r);
    let mut text = String::new();
    let _ = r.read_to_string(&mut text);
    (status, text)
}

#[test]
fn a_recorded_mutual_tls_session_sent_again_to_the_listener_does_nothing() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let t = tls_server();
    let alice = t.tokens[0].clone();
    // the original: a genuine client, through a tap that records what it sends
    let tapped = tap(t.net.addr);
    let through = Net {
        addr: tapped.addr,
        tls: t.net.tls.clone(),
    };
    let (status, text) = mcp_call(
        &through,
        &alice,
        "klatch_post",
        json!({"room": "lobby", "body": "the original"}),
    );
    assert_eq!(status, 200, "{text}");
    assert!(!text.contains("\"isError\":true"), "{text}");
    let recorded = tapped.seen.lock().unwrap().clone();
    assert!(recorded.len() > 500, "the tap saw {} bytes", recorded.len());
    let history = |net: &Net| -> usize {
        let (s, text) = mcp_call(
            net,
            &alice,
            "klatch_history",
            json!({"room": "lobby", "last": 50}),
        );
        assert_eq!(s, 200, "{text}");
        text.matches("the original").count()
    };
    let before = history(&t.net);
    assert!(before >= 1, "the original is not in the room");
    // the replay: the same bytes, unchanged, on a new TCP connection to the listener itself
    for _ in 0..2 {
        let mut s = TcpStream::connect(t.net.addr).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        let _ = s.write_all(&recorded);
        let _ = s.shutdown(std::net::Shutdown::Write);
        let mut answer = Vec::new();
        let _ = s.read_to_end(&mut answer);
        // the listener answered the hello of the recording with its own handshake and then ended the connection:
        // it never completed, so there is no application data to look for, and the room did not change
        assert!(!answer.is_empty(), "the listener said nothing at all");
        assert_eq!(history(&t.net), before, "the replay posted");
    }
    drop(t.server);
}

#[test]
fn a_client_that_would_resume_or_send_early_data_still_gets_a_full_handshake() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Dir::new();
    let (server_ca, client_ca) = (Ca::new("server ca"), Ca::new("client ca"));
    let files = server_files(
        &dir,
        &server_ca.issue("klatch", Use::Server),
        &client_ca,
        0o600,
    );
    let server = Server::started(&dir, "https", &tls_args(&files));
    let leaf = client_ca.issue("worker", Use::Client);
    for version in [&rustls::version::TLS13, &rustls::version::TLS12] {
        let base = client_config(&server_ca, Some(&leaf), Some(&[version]));
        // the config keeps its own resumption store, so a later connection would resume if the listener had handed
        // the earlier one a ticket (TLS 1.3) or a session id it remembers (TLS 1.2)
        let mut config = (*base).clone();
        config.enable_early_data = true;
        let config = Arc::new(config);
        for round in 0..3 {
            let mut tls = tls_connect(server.addr, &config).expect("handshake");
            tls.write_all(b"GET /v1/stream HTTP/1.1\r\nHost: localhost\r\n\r\n")
                .unwrap();
            let mut head = [0u8; 12];
            tls.read_exact(&mut head).unwrap();
            assert_eq!(
                tls.conn.handshake_kind(),
                Some(rustls::HandshakeKind::Full),
                "{:?} round {round} was not a full handshake",
                version.version
            );
        }
    }
    drop(server);
}

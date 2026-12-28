//! `klatch-server http --listen 127.0.0.1:PORT` (#1059, phase 3 of epic #1056; the HTTP transport of #109): the klatch
//! wire protocol (PROTOCOL.md) over HTTP and server-sent events, on loopback only. It is not a second protocol: a stream
//! runs the same session loop as `klatch serve --stdio` and the daemon (`Session` over the one shared gateway), and its
//! frames are the same JSON lines, so a frame means here what it means there.
//!
//! - `GET /v1/stream` opens one session. The answer is `text/event-stream`; its header `X-Klatch-Session` names the
//!   session, and every frame the session writes (`hello` first) is one event: `event: <frame type>`, `data: <the frame
//!   line>`, and for a `message` frame `id: <room>:<seq>`. Closing the connection ends the session.
//! - `POST /v1/frames` with `X-Klatch-Session` writes the frames in the body (JSON lines, as on stdio) into that
//!   session and answers `202` with nothing: the `response` to a request arrives on the stream, as the daemon's does on
//!   its connection. A session that has ended is `404`.
//! - `GET /v1/ws` upgrades to a WebSocket that carries the same frames as text messages, both ways (`wire_ws.rs`, #112).
//! - Resume needs nothing new: sequence numbers are the store's, so a new stream sends `subscribe` with `from_seq` set
//!   to the last `seq` it saw and gets the same messages with the same numbers.
//!
//! **Who is calling.** Both routes need `Authorization: Bearer <token>` and `X-Klatch-Member: <member>`: a worker
//! credential the human issued, checked live (token, expiry, revocation) by `verify_credential`, exactly as the
//! daemon's `identify` and a key bundle are. The result is the evidence `PeerEvidence::Credential`, a verified member.
//! There is no unauthenticated or typed-name tier over HTTP: nothing here can tell who a peer is except the credential,
//! and every refusal is the same `401 unauthorized` (it never says which part was wrong). The token is a header value
//! only: it is never logged, echoed or put in a URL.
//!
//! **Limits.** Loopback only (`loopback::bind_loopback` refuses anything else, naming #157 and #161); 16 KiB of
//! headers, 1 MiB bodies, a 5 second deadline for a request; at most `--max-connections` open connections, the excess
//! answered `503`; connections still without a request head have a pool of their own (`wire_http_preauth.rs`, #2401); the session's own bounded queue and stall limit (#147) for a stream whose reader stopped. One
//! connection serves one exchange (`Connection: close`), so a client opens one connection for its stream and one per POST.
//!
//! This module names no socket type: the listener and the connection come from `loopback`.

use crate::inbox::Inbox;
use crate::loopback::{self, Budget, Head, Limits, Pending, Response, Stream};
use crate::wire_sessions::{Sessions, register};
use crate::wire_sse::SseWriter;
#[cfg(feature = "remote-listeners")]
use crate::wire_ws;
use anyhow::{Context, Result, bail};
use klatch::domain::Principal;
use klatch::gateway::{Identity, LocalIdentity, PeerEvidence, SharedBackend, SharedGateway};
use klatch::session::{Backend, Closer, Session, SessionConfig};
use std::io::{self, BufRead, Read, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{SyncSender, TrySendError};
use std::time::{Duration, Instant};

pub const STREAM_PATH: &str = "/v1/stream";
pub const FRAMES_PATH: &str = "/v1/frames";
pub const MEMBER_HEADER: &str = "x-klatch-member";
pub const SESSION_HEADER: &str = "x-klatch-session";

/// Concurrent connections served by default.
pub const DEFAULT_MAX_CONNECTIONS: usize = 32;

/// What `klatch-server http` was asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    pub listen: String,
    pub max_connections: usize,
    /// Origins the WebSocket route lets through (`--ws-allow-origin`, #112).
    pub ws: crate::wire_ws_caps::Options,
}

/// Read the options after `http`. The address has no default: a server never picks a place by itself.
pub fn parse(args: &[&str]) -> Result<Options> {
    parse_with_limit(args, crate::daemon_fds::soft_limit())
}

/// [`parse`] with the soft descriptor limit given, so a test needs no change of the process limit (#2714, as #2676).
pub(crate) fn parse_with_limit(args: &[&str], soft: Option<u64>) -> Result<Options> {
    let mut listen = None;
    let mut max_connections = DEFAULT_MAX_CONNECTIONS;
    let mut ws = crate::wire_ws_caps::Raw::default();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut value = |name: &str| -> Result<&str> {
            it.next()
                .copied()
                .with_context(|| format!("{name} needs a value"))
        };
        match *a {
            "--listen" => listen = Some(value("--listen")?.to_string()),
            "--max-connections" => {
                max_connections = value("--max-connections")?
                    .parse()
                    .ok()
                    .filter(|n| *n > 0)
                    .context("--max-connections is a positive number")?;
            }
            flag @ ("--ws-allow-origin"
            | "--ws-max-per-member"
            | "--ws-max-age-secs"
            | "--stream-max-per-member"
            | "--stream-max-age-secs"
            | "--mcp-max-per-member") => {
                ws.take(flag, value(flag)?)?;
            }
            other => bail!("unknown option {} for http", klatch::domain::shown(other)),
        }
    }
    crate::daemon_fds::check(max_connections, soft)?;
    Ok(Options {
        listen: listen.context("http needs --listen 127.0.0.1:PORT")?,
        max_connections,
        ws: ws.finish(max_connections, crate::wire_ws_caps::short_limits())?,
    })
}

// ---------------------------------------------------------------------------------------------------------------
// the input of a session: what POSTs put in (`Inbox`, in `inbox.rs`)

/// What every connection thread shares.
pub(crate) struct Shared {
    pub(crate) backend: SharedBackend,
    pub(crate) config: SessionConfig,
    sessions: Sessions,
    /// Forwarded identity headers seen and ignored (#110): names and counts only.
    pub(crate) forwarded: crate::forwarded::Ignored,
    /// The WebSocket route's origins and deadlines (#112).
    pub(crate) ws: crate::wire_ws_caps::Settings,
    #[cfg_attr(not(feature = "remote-listeners"), allow(dead_code))]
    /// Open WebSocket connections per member.
    pub(crate) ws_open: crate::wire_ws_caps::Open,
    /// Open `GET /v1/stream` connections per member (#1517): the WebSocket route's guard, counted apart.
    pub(crate) stream_open: crate::wire_ws_caps::Open,
    /// `POST /mcp` exchanges in flight per member (#2397), counted apart.
    pub(crate) mcp_open: crate::wire_ws_caps::Open,
    /// The plain listener's pool of connections that have not sent a head yet (#2401, `wire_http_preauth.rs`).
    pub(crate) preauth: crate::tls_limits::Handshakes,
}

impl Shared {
    pub(crate) fn new(backend: SharedBackend, config: SessionConfig) -> Shared {
        Shared {
            backend,
            config,
            sessions: Arc::default(),
            forwarded: Default::default(),
            ws: Default::default(),
            ws_open: Default::default(),
            stream_open: Default::default(),
            mcp_open: Default::default(),
            preauth: Default::default(),
        }
    }
}

/// 128 random bits as 32 lower-case hex digits: the name of a session. Not a secret that stands alone (every use also
/// needs the credential), but unguessable all the same.
fn new_session_id() -> io::Result<String> {
    let mut bytes = [0u8; 16];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn is_session_id(s: &str) -> bool {
    s.len() == 32
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

// ---------------------------------------------------------------------------------------------------------------
// who is calling

/// The text of a bearer token in an `Authorization` value: the scheme is matched without regard to case, the token is
/// whatever follows one space.
fn bearer_token(value: &str) -> Option<&str> {
    let (scheme, token) = value.split_once(' ')?;
    (scheme.eq_ignore_ascii_case("bearer") && !token.is_empty()).then_some(token)
}

/// The verified principal a request's credential names, or `None` for every way of not having one.
pub(crate) fn authenticate(backend: &SharedBackend, head: &Head) -> Option<Principal> {
    let member = head.header(MEMBER_HEADER)?;
    let token = bearer_token(head.header("authorization")?)?;
    let checked = backend.verify_credential(member, token).ok()?;
    // the principal is built the way every credential becomes one, and keeps the token it proved (#2344)
    let who = LocalIdentity
        .resolve(&PeerEvidence::Credential {
            member: member.to_string(),
        })
        .ok()?;
    Some(who.with_proof_of(&checked))
}

pub(crate) fn unauthorized() -> Response {
    Response::new(401, "unauthorized")
}

// ---------------------------------------------------------------------------------------------------------------
// serving

/// Answer, then let the client finish what it was sending before the connection closes, so a refusal sent before the
/// body was read is not lost to a reset.
fn reply(stream: &mut Stream, response: &Response) {
    if response.status == 0 {
        return;
    }
    reply_bytes(stream, &response.bytes());
}

/// [`reply`] for an answer already built (the MCP route's JSON answers).
pub(crate) fn reply_bytes(stream: &mut Stream, bytes: &[u8]) {
    let _ = stream.write_all(bytes);
    let _ = stream.flush();
    let _ = stream.shutdown(std::net::Shutdown::Write);
    // a caller that did not prove who it is gets a short drain, so it cannot hold a session slot for long (#2858)
    let (window, mut left) = if bytes.starts_with(b"HTTP/1.1 401") {
        (Duration::from_millis(100), 64 * 1024usize)
    } else {
        (Duration::from_secs(1), 4 * 1024 * 1024usize)
    };
    let until = Instant::now() + window;
    let mut sink = [0u8; 8192];
    while left > 0 && Instant::now() < until {
        let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
        match stream.read(&mut sink) {
            Ok(0) | Err(_) => break,
            Ok(n) => left = left.saturating_sub(n),
        }
    }
    let _ = stream.shutdown(std::net::Shutdown::Both);
}

pub(crate) fn refuse_excess(mut stream: Stream) {
    let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
    let _ = stream.write_all(&Response::new(503, "busy").bytes());
    let _ = stream.shutdown(std::net::Shutdown::Both);
}

/// The routes of the server: each has the one method it takes.
#[derive(Clone, Copy)]
enum Route {
    Stream,
    Frames,
    Mcp,
    #[cfg(feature = "remote-listeners")]
    Ws,
}

impl Route {
    fn of(path: &str) -> Option<Route> {
        match path {
            STREAM_PATH => Some(Route::Stream),
            FRAMES_PATH => Some(Route::Frames),
            crate::mcp_http::PATH => Some(Route::Mcp),
            #[cfg(feature = "remote-listeners")]
            wire_ws::PATH => Some(Route::Ws),
            _ => None,
        }
    }

    fn method(self) -> &'static str {
        match self {
            Route::Stream => "GET",
            #[cfg(feature = "remote-listeners")]
            Route::Ws => "GET",
            Route::Frames | Route::Mcp => "POST",
        }
    }
}

#[cfg_attr(not(feature = "remote-listeners"), allow(dead_code))]
pub(crate) fn serve_connection(stream: Stream, shared: &Shared) {
    serve_gated(stream, shared, None, Limits::default());
}

/// [`serve_connection`] for a connection that holds a place in the pre-authentication pool (`wire_http_preauth.rs`): the
/// place is given up as soon as the head is read, because every route checks the credential before it reads more.
pub(crate) fn serve_gated(
    mut stream: Stream,
    shared: &Shared,
    ticket: Option<crate::tls_limits::Ticket<'_>>,
    limits: Limits,
) {
    let deadline = Instant::now() + limits.deadline;
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let (head, first) = match loopback::read_head(&mut stream, &limits, deadline) {
        Ok(x) => x,
        Err(f) => {
            if let Some(r) = f.response() {
                reply(&mut stream, &r);
            }
            return;
        }
    };
    drop(ticket);
    shared
        .forwarded
        .note(head.headers.iter().map(|(n, _)| n.as_str()));
    let Some(route) = Route::of(&head.path) else {
        return reply(&mut stream, &Response::new(404, "not found"));
    };
    if head.method != route.method() {
        return reply(&mut stream, &method_not_allowed(route.method()));
    }
    let budget = Budget {
        limits: &limits,
        deadline,
    };
    match route {
        Route::Stream => open_session(stream, &head, shared),
        #[cfg(feature = "remote-listeners")]
        Route::Ws => wire_ws::serve(stream, &head, &first, shared),
        Route::Frames => {
            let pending = Pending {
                stream: &mut stream,
                head,
                first,
                budget,
            };
            let response = post_frames(pending, shared);
            reply(&mut stream, &response);
        }
        Route::Mcp => {
            let pending = Pending {
                stream: &mut stream,
                head,
                first,
                budget,
            };
            let bytes = crate::mcp_http::post(pending, shared);
            crate::mcp_http::finish(&mut stream, &bytes);
        }
    }
}

/// `GET /v1/stream` for whoever the credential names; everyone else gets the one `401`. The member is counted, after the
/// credential is verified and under the name it proved, against `--stream-max-per-member`; the refusal is the `503 busy`
/// a full server gives anyone, so it names nobody (#1517). The place is a guard held until this function is left.
fn open_session(mut stream: Stream, head: &Head, shared: &Shared) {
    let Some(who) = authenticate(&shared.backend, head) else {
        return reply(&mut stream, &unauthorized());
    };
    let Some(slot) = shared
        .stream_open
        .claim(&who.member, shared.ws.stream_per_member)
    else {
        return reply(&mut stream, &Response::new(503, "busy"));
    };
    stream_session(stream, &who, shared);
    drop(slot);
}

fn method_not_allowed(allow: &'static str) -> Response {
    let mut r = Response::new(405, "method not allowed");
    r.allow = Some(allow);
    r
}

/// The input of the member's own session `id`, or `None` for one that is another member's or never was.
fn session_input(shared: &Shared, id: &str, member: &str) -> Option<SyncSender<Vec<u8>>> {
    let sessions = shared.sessions.lock().unwrap_or_else(|e| e.into_inner());
    // another member's session is as absent as one that never was
    sessions
        .get(id)
        .filter(|e| is_session_id(id) && e.member == member)
        .map(|e| e.tx.clone())
}

/// `POST /v1/frames`: the credential, then the session, then the body, in that order, so nothing is read from a caller
/// who is not one and nothing is said about a session that is not theirs.
fn post_frames(mut req: Pending, shared: &Shared) -> Response {
    let Some(who) = authenticate(&shared.backend, &req.head) else {
        return unauthorized();
    };
    // a body over the limit is refused before it is read, and before anything is said about the session
    if req.declares_too_large() {
        return loopback::Fault::BodyTooLarge.response().unwrap();
    }
    let Some(id) = req.head.header(SESSION_HEADER) else {
        return Response::new(400, "x-klatch-session is required");
    };
    let Some(tx) = session_input(shared, id, &who.member) else {
        return Response::new(404, "no such session");
    };
    match req.body() {
        Ok(body) => queue_frames(&tx, body),
        Err(refusal) => refusal,
    }
}

/// Put the posted frames (one line each, a missing final newline added) in the session's input.
fn queue_frames(tx: &SyncSender<Vec<u8>>, mut body: Vec<u8>) -> Response {
    if body.is_empty() {
        return Response::new(400, "an empty body carries no frame");
    }
    if body.last() != Some(&b'\n') {
        body.push(b'\n');
    }
    match tx.try_send(body) {
        Ok(()) => Response::new(202, "accepted"),
        Err(TrySendError::Full(_)) => Response::new(429, "the session is busy; retry"),
        Err(TrySendError::Disconnected(_)) => Response::new(404, "no such session"),
    }
}

/// The head of the event stream's answer.
fn stream_head(id: &str) -> String {
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\nConnection: close\r\nX-Accel-Buffering: no\r\nX-Klatch-Session: {id}\r\n\r\n"
    )
}

/// The three handles of one stream's connection, each with its own job.
struct Handles {
    out: Stream,
    watch: Stream,
    shut: Stream,
}

/// Clone the connection three ways and send the head; `None` when either fails.
fn open_stream(stream: &mut Stream, id: &str) -> Option<Handles> {
    let handles = Handles {
        out: stream.try_clone().ok()?,
        watch: stream.try_clone().ok()?,
        shut: stream.try_clone().ok()?,
    };
    stream
        .write_all(stream_head(id).as_bytes())
        .and_then(|()| stream.flush())
        .ok()?;
    Some(handles)
}

/// `GET /v1/stream`: register a session, answer with the event-stream head, and run the session loop until the
/// connection ends. The loop is the one every transport runs.
fn stream_session(mut stream: Stream, who: &Principal, shared: &Shared) {
    let Ok(id) = new_session_id() else {
        reply(
            &mut stream,
            &Response::new(503, "no randomness for a session"),
        );
        return;
    };
    let (registration, rx) = register(&shared.sessions, &id, &who.member);
    let Some(Handles { out, watch, shut }) = open_stream(&mut stream, &id) else {
        return;
    };
    let Ok(aged) = stream.try_clone() else {
        return;
    };
    let _ = stream.set_read_timeout(None);
    let _ = stream.set_write_timeout(None);
    let max_age = shared.ws.stream_max_age;
    let closed = Arc::new(AtomicBool::new(false));
    let gone = closed.clone();
    let closer: Closer = {
        let closed = closed.clone();
        Box::new(move || {
            closed.store(true, Ordering::SeqCst);
            drop(registration);
            let _ = shut.shutdown(std::net::Shutdown::Both);
        })
    };
    let input = io::BufReader::new(Inbox::new(rx, closed));
    crate::wire_stream_run::run(watch, gone, aged, max_age, || {
        let session = Session::over(&shared.backend, who, &shared.config);
        let _ = session.serve_guarded(input_box(input), SseWriter::new(out), Some(closer));
    });
}

fn input_box(input: io::BufReader<Inbox>) -> Box<dyn BufRead + Send> {
    Box::new(input)
}

/// Write the readiness line as one complete write, newline included. `eprintln!` can reach the stream in several
/// writes, so a launcher polling the log could read half an address ("127.0.0.1:" or a port cut short) and parse it
/// (#1173, #1207). Launchers also wait for the newline before they trust the line.
fn announce_listening(out: &mut dyn Write, addr: &dyn std::fmt::Display, max_connections: usize) {
    let line = format!(
        "klatch-server: http listening on {addr} (loopback only, up to {max_connections} connections), GET {STREAM_PATH}, POST {FRAMES_PATH}, POST {} (MCP){}\n",
        crate::mcp_http::PATH,
        crate::wire_ws_caps::LISTENING
    );
    let _ = out.write_all(line.as_bytes());
    let _ = out.flush();
}

/// Run the server until SIGTERM or SIGINT. Order matters: the address is checked (a refusal ends the process before the
/// store is touched), then the store is opened (one that cannot be opened ends it before it listens), then the listener
/// is bound.
pub fn run(opts: &Options) -> Result<()> {
    loopback::check_loopback(&opts.listen)?;
    let gateway: SharedGateway = klatch::member::spawn_shared_gateway()
        .context("the server cannot open the store, so it does not start")?;
    let listener = loopback::bind_loopback(&opts.listen)?;
    crate::daemon::install_signal_handlers_with_hangup();
    announce_listening(
        &mut io::stderr().lock(),
        &listener.local_addr()?,
        opts.max_connections,
    );
    let mut shared = Shared::new(gateway.session_backend(), SessionConfig::default());
    shared.ws.apply(&opts.ws, opts.max_connections);
    crate::forwarded_report::while_reporting(&shared.forwarded, &shared.backend, || {
        loopback::serve_concurrent(
            &listener,
            &crate::daemon::STOP,
            opts.max_connections,
            loopback::Callbacks {
                handler: &|stream| {
                    crate::wire_http_preauth::serve(stream, &shared, opts.max_connections)
                },
                excess: &refuse_excess,
            },
        )
    });
    drop(shared);
    drop(gateway);
    eprintln!("klatch-server: http stopped");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A writer that counts how many separate writes reach it.
    #[derive(Default)]
    struct Counting {
        bytes: Vec<u8>,
        writes: usize,
    }

    impl Write for Counting {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.writes += 1;
            self.bytes.extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn the_listening_line_reaches_the_stream_in_one_write() {
        // A reader that polls the log must never see half of the line, so the whole line is one write (#1173, #1207).
        let mut out = Counting::default();
        announce_listening(&mut out, &"127.0.0.1:43210", 8);
        assert_eq!(out.writes, 1);
        let text = String::from_utf8(out.bytes).unwrap();
        assert!(text.starts_with("klatch-server: http listening on 127.0.0.1:43210 "));
        assert!(text.ends_with('\n'));
    }

    #[test]
    fn session_ids_are_32_hex_digits_and_differ() {
        let (a, b) = (new_session_id().unwrap(), new_session_id().unwrap());
        assert!(is_session_id(&a) && is_session_id(&b));
        assert_ne!(a, b);
        for bad in ["", "abc", &"g".repeat(32), &"A".repeat(32), &"a".repeat(33)] {
            assert!(!is_session_id(bad), "{bad}");
        }
    }

    #[test]
    fn a_bearer_value_has_the_scheme_and_one_token() {
        assert_eq!(bearer_token("Bearer abc"), Some("abc"));
        assert_eq!(bearer_token("bearer abc"), Some("abc"));
        for bad in ["", "Bearer", "Bearer ", "Basic abc", "abc", "Bearerabc"] {
            assert_eq!(bearer_token(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn options_need_an_address_and_take_one_limit() {
        assert!(parse(&[]).is_err());
        assert!(parse(&["--listen"]).is_err());
        assert!(parse(&["--listen", "127.0.0.1:1", "--bogus"]).is_err());
        assert!(parse(&["--listen", "127.0.0.1:1", "--max-connections", "0"]).is_err());
        let o = parse(&["--listen", "127.0.0.1:1", "--max-connections", "3"]).unwrap();
        assert_eq!(o.max_connections, 3);
        assert_eq!(o.listen, "127.0.0.1:1");
        assert_eq!(
            parse(&["--listen", "[::1]:2"]).unwrap().max_connections,
            DEFAULT_MAX_CONNECTIONS
        );
    }
}

#[cfg(test)]
mod echo_tests {
    use super::*;

    /// #1776: an unknown option the operator typed is echoed in the refusal; a terminal escape, a bidi override or a
    /// zero-width character in it must not reach the terminal raw.
    #[test]
    fn an_unknown_option_is_echoed_escaped() {
        let e = format!(
            "{:#}",
            parse(&["--bad\u{1b}[2J\u{202e}\u{200b}"]).expect_err("an unknown option is refused")
        );
        assert!(e.contains("\\u{1b}"), "{e}");
        assert!(
            !e.chars().any(|c| c.is_control()) && !e.contains(['\u{202e}', '\u{200b}']),
            "{e:?}"
        );
    }
}

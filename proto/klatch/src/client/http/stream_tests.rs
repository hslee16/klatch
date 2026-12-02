//! Characterisation and differential tests for the stream reader and the post retry of `http.rs` (#1441). The `old_*`
//! functions are frozen copies of `SseReader::event`, `SseReader::next_frame` and `Shared::post_line` from before the
//! health refactor. A stand-in server on a loopback port scripts the replies, so the live code and the copies are driven
//! by the same bytes and must agree on every frame, error kind and post: nothing accepted that was refused, nothing
//! refused that was accepted. The url and header checks (`parse_url`, `header_safe`) are not touched by that refactor and
//! keep their own tests in `http.rs`.

use super::*;
use std::net::TcpListener;
use std::sync::atomic::AtomicUsize;

/// A stand-in server: each `GET /v1/stream` gets the next scripted body (after a head with its own session id) and is
/// closed; each `POST /v1/frames` is recorded and answered with the next scripted status (202 once they run out).
struct Fake {
    addr: SocketAddr,
    posts: Arc<Mutex<Vec<String>>>,
    stop: Arc<AtomicBool>,
}

impl Drop for Fake {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

fn fake(streams: Vec<Vec<u8>>, statuses: Vec<u16>) -> Fake {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();
    let posts = Arc::new(Mutex::new(Vec::new()));
    let stop = Arc::new(AtomicBool::new(false));
    let (p, s) = (posts.clone(), stop.clone());
    let streams = Mutex::new(std::collections::VecDeque::from(streams));
    let statuses = Mutex::new(std::collections::VecDeque::from(statuses));
    let sessions = AtomicUsize::new(0);
    std::thread::spawn(move || {
        while !s.load(Ordering::SeqCst) {
            let Ok((conn, _)) = listener.accept() else {
                std::thread::sleep(Duration::from_millis(2));
                continue;
            };
            conn.set_nonblocking(false).unwrap();
            serve_one(conn, &streams, &statuses, &sessions, &p);
        }
    });
    Fake { addr, posts, stop }
}

fn serve_one(
    conn: TcpStream,
    streams: &Mutex<std::collections::VecDeque<Vec<u8>>>,
    statuses: &Mutex<std::collections::VecDeque<u16>>,
    sessions: &AtomicUsize,
    posts: &Mutex<Vec<String>>,
) {
    let _ = conn.set_read_timeout(Some(Duration::from_secs(5)));
    let mut r = BufReader::new(conn.try_clone().unwrap());
    let mut first = String::new();
    if r.read_line(&mut first).is_err() {
        return;
    }
    let mut length = 0usize;
    loop {
        let mut h = String::new();
        if r.read_line(&mut h).unwrap_or(0) == 0 || h.trim_end().is_empty() {
            break;
        }
        if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
            length = v.trim().parse().unwrap_or(0);
        }
    }
    let mut w = conn;
    if first.starts_with("GET /v1/stream") {
        let Some(body) = streams.lock().unwrap().pop_front() else {
            let _ = w.write_all(b"HTTP/1.1 503 Unavailable\r\n\r\n");
            return;
        };
        let n = sessions.fetch_add(1, Ordering::SeqCst) + 1;
        let _ = write!(
            w,
            "HTTP/1.1 200 OK\r\nX-Klatch-Session: s{n}\r\nContent-Type: text/event-stream\r\n\r\n"
        );
        let _ = w.write_all(&body);
        let _ = w.flush();
    } else {
        let mut buf = vec![0u8; length];
        let _ = r.read_exact(&mut buf);
        posts
            .lock()
            .unwrap()
            .push(String::from_utf8_lossy(&buf).into_owned());
        let status = statuses.lock().unwrap().pop_front().unwrap_or(202);
        let _ = write!(w, "HTTP/1.1 {status} X\r\nConnection: close\r\n\r\n");
    }
}

fn shared_for(addr: SocketAddr, opts: HttpOptions) -> Arc<Shared> {
    Arc::new(Shared {
        addr,
        member: "m".into(),
        token: "t".into(),
        opts,
        closed: AtomicBool::new(false),
        state: Mutex::new(State::default()),
    })
}

fn quick() -> HttpOptions {
    HttpOptions::new()
        .connect_timeout(Duration::from_secs(5))
        .reconnect_attempts(3)
        .reconnect_delay(Duration::from_millis(5))
}

fn reader(f: &Fake, opts: HttpOptions) -> SseReader {
    let shared = shared_for(f.addr, opts);
    let body = shared.open_stream().unwrap();
    SseReader {
        shared,
        body: Some(body),
        out: Vec::new(),
        pos: 0,
        drop_hello: false,
        rid: 0,
    }
}

// ---- frozen copies -----------------------------------------------------------------------------------------------

fn old_event(this: &mut SseReader) -> io::Result<String> {
    let mut data: Vec<String> = Vec::new();
    loop {
        if this.shared.opts.fault.as_ref().is_some_and(HttpFault::take) {
            return Err(io::ErrorKind::ConnectionReset.into());
        }
        let body = this
            .body
            .as_mut()
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotConnected))?;
        let Some(line) = read_line(body)? else {
            return Err(io::ErrorKind::UnexpectedEof.into());
        };
        if line.is_empty() {
            if !data.is_empty() {
                return Ok(data.join("\n"));
            }
        } else if let Some(d) = line.strip_prefix("data:") {
            data.push(d.strip_prefix(' ').unwrap_or(d).to_string());
        }
    }
}

fn old_next_frame(this: &mut SseReader) -> Option<String> {
    loop {
        if this.shared.is_closed() {
            return None;
        }
        match old_event(this) {
            Ok(data) => {
                if this.drop_hello {
                    this.drop_hello = false;
                    if serde_json::from_str::<Value>(&data).is_ok_and(|f| f["type"] == "hello") {
                        continue;
                    }
                }
                this.shared.note_seen(&data);
                return Some(data);
            }
            Err(_) if this.shared.is_closed() => return None,
            Err(_) => {
                if !this.reconnect() {
                    return None;
                }
            }
        }
    }
}

fn old_post_line(this: &Shared, line: &str) -> io::Result<()> {
    for attempt in 0..POST_ATTEMPTS {
        if this.is_closed() {
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "the session is closed",
            ));
        }
        let session = this.lock().session.clone();
        let status = this.post_once(&session, line)?;
        match status {
            202 => return Ok(()),
            429 if attempt + 1 < POST_ATTEMPTS => std::thread::sleep(POST_RETRY),
            other => {
                return Err(io::Error::other(format!(
                    "the server answered {other} to a post"
                )));
            }
        }
    }
    Err(io::Error::other("the session's inbox stayed full"))
}

// ---- event -------------------------------------------------------------------------------------------------------

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 as usize
    }
}

fn stream_text(rng: &mut Rng) -> Vec<u8> {
    const LINES: [&str; 13] = [
        "data: one",
        "data:two",
        "data:",
        "data: ",
        "data:  spaced",
        ": heartbeat",
        "event: message",
        "id: 7",
        "retry: 100",
        "",
        "",
        "junk without a colon",
        "DATA: upper",
    ];
    let mut out = String::new();
    for _ in 0..(rng.next() % 12) {
        out.push_str(LINES[rng.next() % LINES.len()]);
        out.push_str(["\n", "\r\n"][rng.next() % 2]);
    }
    // sometimes the stream ends inside a line
    if rng.next().is_multiple_of(3) {
        out.push_str("data: unfinished");
    }
    out.into_bytes()
}

fn drain(mut next: impl FnMut() -> io::Result<String>) -> Vec<String> {
    let mut seen = Vec::new();
    loop {
        match next() {
            Ok(d) => seen.push(format!("ok {d:?}")),
            Err(e) => {
                seen.push(format!("err {:?}", e.kind()));
                return seen;
            }
        }
        assert!(seen.len() < 100);
    }
}

#[test]
fn an_event_is_its_data_lines_joined_and_agrees_with_the_original_on_many_streams() {
    let mut rng = Rng(0x2545_f491_4f6c_dd1d);
    let mut with_events = 0;
    for _ in 0..120 {
        let bytes = stream_text(&mut rng);
        let (fa, fb) = (
            fake(vec![bytes.clone()], vec![]),
            fake(vec![bytes.clone()], vec![]),
        );
        let (mut a, mut b) = (reader(&fa, quick()), reader(&fb, quick()));
        let new = drain(|| a.event());
        let old = drain(|| old_event(&mut b));
        assert_eq!(new, old, "{:?}", String::from_utf8_lossy(&bytes));
        if new.len() > 1 {
            with_events += 1;
        }
    }
    assert!(with_events > 30, "{with_events}");
}

#[test]
fn an_event_pinned_cases() {
    let f = fake(
        vec![b": hi\nevent: x\ndata: a\ndata:b\n\n\n\ndata:\n\nid: 3\n".to_vec()],
        vec![],
    );
    let mut r = reader(&f, quick());
    assert_eq!(r.event().unwrap(), "a\nb");
    assert_eq!(r.event().unwrap(), "");
    assert_eq!(r.event().unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
    // no body: not connected; the fault wins over everything
    r.body = None;
    assert_eq!(r.event().unwrap_err().kind(), io::ErrorKind::NotConnected);
    let fault = HttpFault::new();
    let g = fake(vec![b"data: z\n\n".to_vec()], vec![]);
    let mut r = reader(&g, quick().fault(&fault));
    fault.fail_next_read();
    assert_eq!(
        r.event().unwrap_err().kind(),
        io::ErrorKind::ConnectionReset
    );
    assert_eq!(r.event().unwrap(), "z");
}

// ---- next_frame --------------------------------------------------------------------------------------------------

fn frames(r: &mut SseReader, old: bool, n: usize) -> Vec<Option<String>> {
    (0..n)
        .map(|_| {
            if old {
                old_next_frame(r)
            } else {
                r.next_frame()
            }
        })
        .collect()
}

fn session_script() -> Vec<Vec<u8>> {
    vec![
        // the first session: a hello, a subscription note is made by the test, two messages, then the stream ends
        b"data: {\"type\":\"hello\"}\n\ndata: {\"type\":\"message\",\"room\":\"r\",\"seq\":4}\n\ndata: {\"type\":\"message\",\"room\":\"r\",\"seq\":5}\n\n".to_vec(),
        // the second: its hello is dropped, a hello later is kept, an unknown room moves nothing
        b"data: {\"type\":\"hello\"}\n\ndata: {\"type\":\"message\",\"room\":\"r\",\"seq\":6}\n\ndata: {\"type\":\"hello\"}\n\ndata: {\"type\":\"message\",\"room\":\"other\",\"seq\":9}\n\n".to_vec(),
    ]
}

fn run_session(old: bool) -> (Vec<Option<String>>, Vec<String>, HashMap<String, u64>) {
    let f = fake(session_script(), vec![]);
    let mut r = reader(&f, quick());
    r.shared.lock().subs.insert("r".into(), 0);
    let got = frames(&mut r, old, 7);
    let posts = f.posts.lock().unwrap().clone();
    let subs = r.shared.lock().subs.clone();
    (got, posts, subs)
}

#[test]
fn the_reader_reconnects_drops_the_new_hello_resubscribes_from_the_last_seq_and_agrees_with_the_original()
 {
    let (got, posts, subs) = run_session(false);
    let text = |i: usize| got[i].clone().unwrap_or_default();
    assert!(text(0).contains("hello"));
    assert!(text(1).contains("\"seq\":4") && text(2).contains("\"seq\":5"));
    // the reconnect: the second session's first hello was dropped, so the next frame is the message from seq 6
    assert!(text(3).contains("\"seq\":6"), "{got:?}");
    assert!(text(4).contains("hello"), "a later hello is kept: {got:?}");
    assert!(text(5).contains("\"room\":\"other\""));
    // the third session does not exist: the reconnect fails after its attempts and the session is over
    assert_eq!(got[6], None);
    assert_eq!(posts.len(), 1, "{posts:?}");
    let sub: Value = serde_json::from_str(posts[0].trim()).unwrap();
    assert_eq!(sub["method"], "subscribe");
    assert_eq!(sub["params"], json!({"room": "r", "from_seq": 5}));
    assert_eq!(subs.get("r"), Some(&6));

    let old = run_session(true);
    assert_eq!((got, posts, subs), old);
}

#[test]
fn a_closed_session_ends_the_reader_and_a_failed_reconnect_does_too() {
    for old in [false, true] {
        let f = fake(vec![b"data: {\"type\":\"message\"}\n\n".to_vec()], vec![]);
        let mut r = reader(&f, quick());
        assert!(
            (if old {
                old_next_frame(&mut r)
            } else {
                r.next_frame()
            })
            .unwrap()
            .contains("message")
        );
        r.shared.shut();
        assert_eq!(
            if old {
                old_next_frame(&mut r)
            } else {
                r.next_frame()
            },
            None
        );
        // no reconnect attempts at all: a stream that ends is the end
        let g = fake(vec![Vec::new()], vec![]);
        let mut r = reader(&g, quick().reconnect_attempts(0));
        assert_eq!(
            if old {
                old_next_frame(&mut r)
            } else {
                r.next_frame()
            },
            None
        );
    }
}

// ---- post_line ---------------------------------------------------------------------------------------------------

fn post_with(statuses: Vec<u16>, old: bool, close_first: bool) -> (String, usize) {
    let f = fake(vec![Vec::new()], statuses);
    let shared = shared_for(f.addr, quick());
    shared.lock().session = "s1".into();
    if close_first {
        shared.shut();
    }
    let result = if old {
        old_post_line(&shared, "{\"x\":1}\n")
    } else {
        shared.post_line("{\"x\":1}\n")
    };
    let shown = match result {
        Ok(()) => "ok".to_string(),
        Err(e) => format!("err {:?} {e}", e.kind()),
    };
    let n = f.posts.lock().unwrap().len();
    (shown, n)
}

#[test]
fn a_post_is_retried_while_the_inbox_is_full_and_agrees_with_the_original() {
    let cases: Vec<(Vec<u16>, bool, &str)> = vec![
        (vec![], false, "ok"),
        (vec![202], false, "ok"),
        (vec![429, 202], false, "ok"),
        (vec![429, 429, 429, 202], false, "ok"),
        (
            vec![500],
            false,
            "err Other the server answered 500 to a post",
        ),
        (
            vec![401],
            false,
            "err Other the server answered 401 to a post",
        ),
        (
            vec![429, 500],
            false,
            "err Other the server answered 500 to a post",
        ),
        (
            vec![201],
            false,
            "err Other the server answered 201 to a post",
        ),
        (vec![202], true, "err BrokenPipe the session is closed"),
    ];
    for (statuses, closed, want) in cases {
        let new = post_with(statuses.clone(), false, closed);
        let old = post_with(statuses.clone(), true, closed);
        assert_eq!(new, old, "{statuses:?}");
        assert_eq!(new.0, want, "{statuses:?}");
    }
}

#[test]
fn a_post_that_meets_a_full_inbox_for_every_attempt_gives_up_with_the_last_status() {
    let all_full = vec![429u16; POST_ATTEMPTS as usize];
    let new = post_with(all_full.clone(), false, false);
    assert_eq!(new.0, "err Other the server answered 429 to a post");
    assert_eq!(new.1, POST_ATTEMPTS as usize);
    assert_eq!(new, post_with(all_full, true, false));
}

#[test]
fn a_post_to_nobody_is_the_connect_error() {
    // a port nothing listens on: bind and drop
    let addr = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let shared = shared_for(addr, quick());
    let new = shared.post_line("x\n").unwrap_err();
    let old = old_post_line(&shared, "x\n").unwrap_err();
    assert_eq!((new.kind(), new.to_string()), (old.kind(), old.to_string()));
}

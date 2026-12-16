//! MCP over Streamable HTTP on the listener of `klatch-server http` (#1060, phase 4 of epic #1056): `POST /mcp` with one
//! JSON-RPC message per request (specification revision 2025-06-18), loopback only, the credential of phase 3 on every
//! request. The server runs as a child process against a temp store; a test is a client of plain sockets with a read
//! timeout on every one, and never reads an open event stream to its end (heartbeats keep resetting a timeout). Covered:
//! the credential matrix; `initialize` with the tools capability and no channel capability (channels are stdio only);
//! the ten tools acting as the credential's member (an argument that names someone else is ignored); notifications
//! answered `202`; JSON-RPC and HTTP errors; the Origin, Accept and protocol-version checks; sizes; the connection cap
//! shared with the wire routes; a credential revoked while a client goes on is refused at once.

// helpers in the shape of tests/http_wire.rs; not every one is used here
#![allow(dead_code)]

#[path = "../../klatch/tests/common/orphan_guard.rs"]
mod orphan_guard;
use orphan_guard::Guarded;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::os::unix::fs::DirBuilderExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

static N: AtomicU32 = AtomicU32::new(0);
/// The library reads its environment (credential setup and the conformance run open a store in this process): one test
/// at a time may set it.
static ENV: Mutex<()> = Mutex::new(());

/// A short directory under /tmp with a store home in it.
struct Dir(PathBuf);

impl Dir {
    fn new() -> Dir {
        let n = N.fetch_add(1, Ordering::SeqCst);
        let dir = PathBuf::from(format!("/tmp/kh{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for sub in ["", "h"] {
            std::fs::DirBuilder::new()
                .mode(0o700)
                .create(dir.join(sub))
                .unwrap();
        }
        Dir(dir)
    }
    fn home(&self) -> PathBuf {
        self.0.join("h")
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!(
                "server log of {}:\n{}",
                self.0.display(),
                std::fs::read_to_string(self.0.join("err.log")).unwrap_or_default()
            );
        }
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Issue a credential for `member` in the store of `dir` (this process reads the environment: the caller holds ENV).
fn issue_credential(dir: &Dir, member: &str) -> String {
    issue_credential_for(dir, member, 3600)
}

/// [`issue_credential`] with a life of `ttl` seconds (also the idle timeout).
fn issue_credential_for(dir: &Dir, member: &str, ttl: i64) -> String {
    unsafe {
        std::env::set_var("KLATCH_HOME", dir.home());
        std::env::set_var("KLATCH_KEY_DIR", dir.home().join("keys"));
        std::env::remove_var("KLATCH_NAME");
        std::env::remove_var("KLATCH_IDENTITY_FILE");
    }
    let store = klatch::member::custody::open_store(&klatch::member::db_path().unwrap()).unwrap();
    let gateway =
        klatch::gateway::Gateway::new(store, klatch::member::CliClock, klatch::gateway::AllowAll);
    let spec = klatch::gateway::CredentialSpec {
        member,
        clearance: "public",
        ttl,
        max_life: None,
        parent: None,
    };
    let token = gateway
        .admin_issue_credential(&klatch::domain::Principal::unattributed("launcher"), &spec)
        .unwrap();
    token.to_text().to_string()
}

/// The address the readiness line names. Trust the line only once it is complete (its newline is there), never half an
/// address (#1173, #1207).
fn logged_addr(log: &str) -> Option<SocketAddr> {
    let rest = log.split("http listening on ").nth(1)?;
    if !rest.contains('\n') {
        return None;
    }
    Some(
        rest.split_whitespace()
            .next()?
            .parse()
            .expect("the logged address"),
    )
}

struct Server {
    child: Child,
    addr: SocketAddr,
    log: PathBuf,
}

impl Server {
    fn start(dir: &Dir, args: &[&str]) -> Child {
        Command::new(env!("CARGO_BIN_EXE_klatch-server"))
            .arg("http")
            .args(args)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", dir.home())
            .env("KLATCH_HOME", dir.home())
            .env("KLATCH_KEY_DIR", dir.home().join("keys"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::from(
                std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(dir.0.join("err.log"))
                    .unwrap(),
            ))
            .spawn()
            .guarded()
            .expect("start klatch-server")
    }

    /// Start on a port the system chooses and wait until the log names it.
    fn started(dir: &Dir, extra: &[&str]) -> Server {
        let mut args = vec!["--listen", "127.0.0.1:0"];
        args.extend_from_slice(extra);
        let mut server = Server {
            child: Self::start(dir, &args),
            addr: "127.0.0.1:0".parse().unwrap(),
            log: dir.0.join("err.log"),
        };
        let until = Instant::now() + Duration::from_secs(60);
        while Instant::now() < until {
            let text = std::fs::read_to_string(&server.log).unwrap_or_default();
            if let Some(addr) = logged_addr(&text) {
                server.addr = addr;
                return server;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        panic!(
            "the server never listened; its stderr was:\n{}",
            std::fs::read_to_string(&server.log).unwrap_or_default()
        );
    }

    fn signal(&self, sig: libc::c_int) {
        unsafe {
            libc::kill(self.child.id() as libc::pid_t, sig);
        }
    }

    fn finish(mut self) -> (std::process::ExitStatus, String) {
        let until = Instant::now() + Duration::from_secs(20);
        let status = loop {
            if let Some(s) = self.child.try_wait().unwrap() {
                break s;
            }
            assert!(Instant::now() < until, "the server did not stop");
            std::thread::sleep(Duration::from_millis(20));
        };
        (
            status,
            std::fs::read_to_string(&self.log).unwrap_or_default(),
        )
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        unsafe {
            libc::kill(self.child.id() as libc::pid_t, libc::SIGKILL);
        }
        let _ = self.child.wait();
    }
}

/// The largest reply body a test parses; the server's own answers are far smaller.
const MAX_REPLY_BYTES: usize = 256 * 1024;

/// The members a JSON-RPC 2.0 reply from `/mcp` may carry; any other member is a failure, not ignored.
const RPC_MEMBERS: [&str; 4] = ["jsonrpc", "id", "result", "error"];

/// Parse a JSON-RPC reply body: refuse one above `MAX_REPLY_BYTES` before parsing, deserialize into a JSON object (not an
/// array or a scalar), and check the fixed shape (version `2.0`, an `id`, only the known members). Hands back the whole
/// message as a `Value` for the tests to index.
fn parse_reply(body: &str) -> Result<Value, String> {
    if body.len() > MAX_REPLY_BYTES {
        return Err(format!("reply of {} bytes is over the bound", body.len()));
    }
    let obj: serde_json::Map<String, Value> =
        serde_json::from_str(body).map_err(|e| format!("{body:?}: {e}"))?;
    if let Some(k) = obj.keys().find(|k| !RPC_MEMBERS.contains(&k.as_str())) {
        return Err(format!("unknown member {k:?}"));
    }
    if obj.get("jsonrpc") != Some(&json!("2.0")) {
        return Err(format!("jsonrpc is {:?}, not 2.0", obj.get("jsonrpc")));
    }
    if !obj.contains_key("id") {
        return Err("no id".to_string());
    }
    Ok(Value::Object(obj))
}

#[test]
fn parse_reply_accepts_a_json_rpc_reply_and_rejects_the_rest() {
    let v = parse_reply(r#"{"jsonrpc":"2.0","id":4,"result":{}}"#).unwrap();
    assert_eq!(v["id"], 4);
    let v = parse_reply(r#"{"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"x"}}"#)
        .unwrap();
    assert_eq!(v["error"]["code"], -32700);
    assert_eq!(v["id"], Value::Null);
    assert!(parse_reply("{not json").is_err());
    assert!(parse_reply("").is_err());
    assert!(parse_reply(r#"{"jsonrpc":"2.0","id":1,"extra":true}"#).is_err());
    assert!(parse_reply(r#"{"jsonrpc":"1.0","id":1,"result":{}}"#).is_err());
    let big = format!(
        r#"{{"jsonrpc":"2.0","id":1,"result":"{}"}}"#,
        "a".repeat(MAX_REPLY_BYTES)
    );
    assert!(parse_reply(&big).unwrap_err().contains("over the bound"));
}

/// One whole HTTP exchange: status, headers (names lower-cased) and body.
struct Reply {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
}

impl Reply {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }
}

fn send_request(
    addr: SocketAddr,
    (method, path): (&str, &str),
    headers: &[(&str, &str)],
    body: &[u8],
) -> TcpStream {
    let mut s = TcpStream::connect(addr).expect("connect");
    s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let mut head = format!("{method} {path} HTTP/1.1\r\nHost: localhost\r\n");
    for (n, v) in headers {
        head.push_str(&format!("{n}: {v}\r\n"));
    }
    if method == "POST" {
        head.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    head.push_str("\r\n");
    // the server may answer and close before it has read everything (a refusal): a failed write is not a failure
    let _ = s.write_all(head.as_bytes());
    let _ = s.write_all(body);
    s
}

fn read_head(r: &mut BufReader<TcpStream>) -> (u16, Vec<(String, String)>) {
    let mut line = String::new();
    r.read_line(&mut line).expect("a status line");
    let status: u16 = line
        .split(' ')
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| panic!("status line {line:?}"));
    let mut headers = Vec::new();
    loop {
        let mut h = String::new();
        r.read_line(&mut h).unwrap();
        let h = h.trim_end();
        if h.is_empty() {
            break;
        }
        let (n, v) = h.split_once(':').unwrap();
        headers.push((n.to_ascii_lowercase(), v.trim().to_string()));
    }
    (status, headers)
}

fn exchange(
    addr: SocketAddr,
    target: (&str, &str),
    headers: &[(&str, &str)],
    body: &[u8],
) -> Reply {
    let s = send_request(addr, target, headers, body);
    let mut r = BufReader::new(s);
    let (status, headers) = read_head(&mut r);
    let mut body = String::new();
    let _ = r.read_to_string(&mut body);
    Reply {
        status,
        headers,
        body,
    }
}

/// Only the status of an exchange: the connection is dropped after the head. For a request whose answer may be an event
/// stream, which never ends (heartbeats keep resetting a read timeout, so reading it to the end would wait forever).
fn status_of(addr: SocketAddr, path: &str, headers: &[(&str, &str)]) -> u16 {
    let s = send_request(addr, ("GET", path), headers, b"");
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    read_head(&mut BufReader::new(s)).0
}

fn auth<'a>(member: &'a str, token: &'a str, bearer: &'a str) -> [(&'a str, &'a str); 2] {
    let _ = (member, token);
    [("X-Klatch-Member", member), ("Authorization", bearer)]
}

/// Whether a read error just means the stream is over.
fn ended_stream(kind: std::io::ErrorKind) -> bool {
    matches!(
        kind,
        std::io::ErrorKind::WouldBlock
            | std::io::ErrorKind::TimedOut
            | std::io::ErrorKind::ConnectionReset
    )
}

/// An event being read, line by line.
#[derive(Default)]
struct Event {
    id: Option<String>,
    data: Option<Value>,
}

impl Event {
    /// Take one line of the stream; the finished event when the line is the blank one that ends it.
    fn take_line(&mut self, line: &str) -> Option<(Option<String>, Value)> {
        if line.is_empty() {
            let data = self.data.take()?;
            return Some((self.id.take(), data));
        }
        if line.starts_with(':') || line.starts_with("event: ") {
            // a comment, or the event name (the frame's type): checked where a test cares
            return None;
        }
        if let Some(v) = line.strip_prefix("id: ") {
            self.id = Some(v.to_string());
        } else if let Some(v) = line.strip_prefix("data: ") {
            assert!(self.data.is_none(), "one data line per event");
            self.data = Some(serde_json::from_str(v).unwrap_or_else(|e| panic!("{v:?}: {e}")));
        } else {
            panic!("unexpected line in the stream: {line:?}");
        }
        None
    }
}

/// One server-sent-events session of a member.
struct Sse {
    addr: SocketAddr,
    member: String,
    bearer: String,
    session: String,
    r: BufReader<TcpStream>,
    /// Frames that arrived while a response was awaited, with the `id:` line each came with.
    extra: Vec<(Option<String>, Value)>,
    next: u32,
}

impl Sse {
    fn open(addr: SocketAddr, member: &str, token: &str) -> Sse {
        let bearer = format!("Bearer {token}");
        let s = send_request(
            addr,
            ("GET", "/v1/stream"),
            &auth(member, token, &bearer),
            b"",
        );
        let mut r = BufReader::new(s);
        let (status, headers) = read_head(&mut r);
        assert_eq!(status, 200, "{headers:?}");
        let get = |n: &str| {
            headers
                .iter()
                .find(|(h, _)| h == n)
                .map(|(_, v)| v.clone())
                .unwrap_or_default()
        };
        assert!(get("content-type").starts_with("text/event-stream"));
        assert_eq!(get("cache-control"), "no-store");
        let session = get("x-klatch-session");
        assert!(session.len() >= 32, "{session:?}");
        Sse {
            addr,
            member: member.into(),
            bearer,
            session,
            r,
            extra: Vec::new(),
            next: 0,
        }
    }

    /// The next line of the stream, `None` when the stream ended (closed, reset or timed out).
    fn read_line(&mut self) -> Option<String> {
        let mut line = String::new();
        match self.r.read_line(&mut line) {
            Ok(0) => None,
            Ok(_) => Some(line.trim_end_matches(['\r', '\n']).to_string()),
            Err(e) if ended_stream(e.kind()) => None,
            Err(e) => panic!("read: {e}"),
        }
    }

    /// The next event: its `id:` line (when it has one) and the frame in its `data:` line. Comment lines are skipped.
    fn recv(&mut self) -> Option<(Option<String>, Value)> {
        let mut event = Event::default();
        loop {
            let line = self.read_line()?;
            if let Some(done) = event.take_line(&line) {
                return Some(done);
            }
        }
    }

    fn frame(&mut self) -> Value {
        self.recv().expect("a frame").1
    }

    /// POST one frame (a JSON line) to this session; the status.
    fn post_frame(&self, frame: &Value) -> u16 {
        let mut body = frame.to_string().into_bytes();
        body.push(b'\n');
        let mut h = auth(&self.member, "", &self.bearer).to_vec();
        h.push(("X-Klatch-Session", &self.session));
        exchange(self.addr, ("POST", "/v1/frames"), &h, &body).status
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        self.next += 1;
        let id = format!("r{}", self.next);
        let status = self
            .post_frame(&json!({"v":1,"type":"request","id":id,"method":method,"params":params}));
        assert_eq!(status, 202);
        loop {
            let (eid, f) = self
                .recv()
                .unwrap_or_else(|| panic!("closed before the response to {method}"));
            if f["type"] == "response" && f["id"] == id.as_str() {
                return f;
            }
            self.extra.push((eid, f));
        }
    }

    fn post(&mut self, room: &str, body: &str) -> i64 {
        let r = self.request("post", json!({"room": room, "body": body}));
        assert_eq!(r["ok"], true, "{r}");
        r["result"]["seq"].as_i64().unwrap()
    }
}

// ---------------------------------------------------------------------------------------------------------------

const MCP: &str = "/mcp";

/// Who a request is for: the server's address, the member, and the token.
type Who<'a> = (SocketAddr, &'a str, &'a str);

fn bearer(token: &str) -> String {
    format!("Bearer {token}")
}

/// One JSON-RPC POST to `/mcp` as `member` with `token`, and the whole reply (a JSON answer is a short body that ends).
fn mcp_post((addr, member, token): Who, extra: &[(&str, &str)], body: &[u8]) -> Reply {
    let b = bearer(token);
    let mut h = vec![
        ("X-Klatch-Member", member),
        ("Authorization", b.as_str()),
        ("Content-Type", "application/json"),
        ("Accept", "application/json, text/event-stream"),
    ];
    h.extend_from_slice(extra);
    exchange(addr, ("POST", MCP), &h, body)
}

fn rpc(who: Who, id: u64, method: &str, params: Value) -> Value {
    let body = json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}).to_string();
    let r = mcp_post(who, &[], body.as_bytes());
    assert_eq!(r.status, 200, "{method}: {}", r.body);
    assert!(
        r.header("content-type")
            .is_some_and(|c| c.starts_with("application/json")),
        "{:?}",
        r.headers
    );
    parse_reply(&r.body).unwrap_or_else(|e| panic!("{e}"))
}

fn call(who: Who, tool: &str, args: Value) -> Value {
    rpc(
        who,
        7,
        "tools/call",
        json!({"name": tool, "arguments": args}),
    )["result"]
        .clone()
}

const PING: &[u8] = br#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;

#[test]
fn every_mcp_request_needs_a_live_credential_for_the_member_named() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Dir::new();
    let token = issue_credential(&dir, "w-1");
    let _other = issue_credential(&dir, "w-2");
    let s = Server::started(&dir, &[]);
    let good = bearer(&token);
    let wrong = bearer(&"0".repeat(64));
    let cases: Vec<Vec<(&str, &str)>> = vec![
        vec![],
        vec![("X-Klatch-Member", "w-1")],
        vec![("Authorization", good.as_str())],
        vec![
            ("X-Klatch-Member", "w-1"),
            ("Authorization", wrong.as_str()),
        ],
        vec![("X-Klatch-Member", "w-2"), ("Authorization", good.as_str())],
        vec![("X-Klatch-Member", "w-1"), ("Authorization", "Basic abc")],
        // a typed name is no credential here either
        vec![("X-Klatch-Member", "alice")],
    ];
    for headers in &cases {
        let r = exchange(s.addr, ("POST", MCP), headers, PING);
        assert_eq!(r.status, 401, "{headers:?}");
        assert_eq!(r.body, "unauthorized");
        assert!(!r.body.contains(&token) && !r.headers.iter().any(|(_, v)| v.contains(&token)));
    }
    let r = rpc((s.addr, "w-1", &token), 1, "ping", json!({}));
    assert_eq!(r["result"], json!({}));
    s.signal(libc::SIGTERM);
    let (_status, log) = s.finish();
    assert!(!log.contains(&token), "{log}");
}

#[test]
fn a_revoked_credential_is_refused_on_the_next_request() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Dir::new();
    let token = issue_credential(&dir, "w-1");
    let s = Server::started(&dir, &[]);
    assert_eq!(
        rpc((s.addr, "w-1", &token), 1, "ping", json!({}))["result"],
        json!({})
    );
    let store = klatch::member::custody::open_store(&klatch::member::db_path().unwrap()).unwrap();
    let gateway =
        klatch::gateway::Gateway::new(store, klatch::member::CliClock, klatch::gateway::AllowAll);
    gateway
        .admin_revoke_credential(&klatch::domain::Principal::unattributed("launcher"), "w-1")
        .unwrap();
    drop(gateway);
    let r = mcp_post((s.addr, "w-1", &token), &[], PING);
    assert_eq!(r.status, 401);
}

#[test]
fn initialize_offers_the_tools_and_never_the_channel_capability() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Dir::new();
    let token = issue_credential(&dir, "w-1");
    let s = Server::started(&dir, &[]);
    let r = rpc(
        (s.addr, "w-1", &token),
        1,
        "initialize",
        json!({"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"0"}}),
    );
    let result = &r["result"];
    assert_eq!(r["id"], 1);
    assert_eq!(result["protocolVersion"], "2025-06-18");
    assert!(result["capabilities"]["tools"].is_object(), "{result}");
    // channels (notifications/claude/channel) are a stdio feature: nothing over HTTP can push one
    assert!(
        result["capabilities"].get("experimental").is_none(),
        "{result}"
    );
    assert!(!result.to_string().contains("claude/channel"), "{result}");
    assert_eq!(result["serverInfo"]["name"], "klatch");
    let instr = result["instructions"].as_str().unwrap();
    assert!(instr.contains("w-1"), "{instr}");
    let list = rpc((s.addr, "w-1", &token), 2, "tools/list", json!({}));
    let mut names: Vec<&str> = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "klatch_asks",
            "klatch_claim",
            "klatch_history",
            "klatch_invite",
            "klatch_join",
            "klatch_post",
            "klatch_read",
            "klatch_release",
            "klatch_wait",
            "klatch_who"
        ]
    );
}

#[test]
fn tools_act_as_the_member_of_the_credential_and_share_one_gateway() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Dir::new();
    let t1 = issue_credential(&dir, "w-1");
    let t2 = issue_credential(&dir, "w-2");
    let s = Server::started(&dir, &[]);
    for (m, t) in [("w-1", &t1), ("w-2", &t2)] {
        let r = call((s.addr, m, t), "klatch_join", json!({"room": "lobby"}));
        assert_eq!(r["isError"], false, "{r}");
    }
    // `member` and `sender` arguments are not who is calling
    let r = call(
        (s.addr, "w-1", &t1),
        "klatch_post",
        json!({"room": "lobby", "body": "hello over mcp", "member": "w-2", "sender": "w-2"}),
    );
    assert_eq!(r["isError"], false, "{r}");
    let read = call(
        (s.addr, "w-2", &t2),
        "klatch_read",
        json!({"room": "lobby"}),
    );
    assert_eq!(read["isError"], false, "{read}");
    let text = read["structuredContent"].to_string();
    assert!(
        text.contains("hello over mcp") && text.contains("w-1"),
        "{text}"
    );
    assert!(!text.contains("\"sender\":\"w-2\""), "{text}");
    // a wire session on the same listener sees the same store: the message has the next number for both transports
    let mut sse = Sse::open(s.addr, "w-2", &t2);
    assert_eq!(sse.frame()["type"], "hello");
    let seq = sse.post("lobby", "hello over sse");
    let again = call(
        (s.addr, "w-1", &t1),
        "klatch_post",
        json!({"room":"lobby","body":"third"}),
    );
    assert_eq!(again["isError"], false, "{again}");
    assert_eq!(again["structuredContent"]["seq"].as_i64().unwrap(), seq + 1);
}

#[test]
fn a_notification_or_a_response_from_the_client_is_accepted_with_no_body() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Dir::new();
    let token = issue_credential(&dir, "w-1");
    let s = Server::started(&dir, &[]);
    for body in [
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        r#"{"jsonrpc":"2.0","id":9,"result":{}}"#,
    ] {
        let r = mcp_post((s.addr, "w-1", &token), &[], body.as_bytes());
        assert_eq!(r.status, 202, "{body}");
        assert_eq!(r.body, "");
    }
}

#[test]
fn bad_json_a_batch_and_an_unknown_method_get_json_rpc_errors() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Dir::new();
    let token = issue_credential(&dir, "w-1");
    let s = Server::started(&dir, &[]);
    let r = mcp_post((s.addr, "w-1", &token), &[], b"{not json");
    assert_eq!(r.status, 400);
    let v = parse_reply(&r.body).unwrap();
    assert_eq!(v["error"]["code"], -32700, "{v}");
    assert_eq!(v["id"], Value::Null);
    // batches are gone from the 2025-06-18 revision
    let r = mcp_post(
        (s.addr, "w-1", &token),
        &[],
        br#"[{"jsonrpc":"2.0","id":1,"method":"ping"}]"#,
    );
    assert_eq!(r.status, 400);
    let v = parse_reply(&r.body).unwrap();
    assert_eq!(v["error"]["code"], -32600, "{v}");
    let r = mcp_post((s.addr, "w-1", &token), &[], b"");
    assert_eq!(r.status, 400);
    // an unknown method is a JSON-RPC error in a 200, as on stdio
    let v = rpc((s.addr, "w-1", &token), 3, "no/such", json!({}));
    assert_eq!(v["error"]["code"], -32601, "{v}");
    // pretty-printed JSON (newlines inside the body) is one message
    let pretty = "{\n \"jsonrpc\": \"2.0\",\n \"id\": 4,\n \"method\": \"ping\"\n}\n";
    let r = mcp_post((s.addr, "w-1", &token), &[], pretty.as_bytes());
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(parse_reply(&r.body).unwrap()["id"], 4);
}

#[test]
fn the_origin_accept_and_protocol_version_headers_are_checked() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Dir::new();
    let token = issue_credential(&dir, "w-1");
    let s = Server::started(&dir, &[]);
    // a page on another origin (DNS rebinding) is refused even with a valid credential
    for origin in [
        "http://evil.example",
        "http://127.0.0.1.evil.example:80",
        "null",
        "https://localhost.evil.example",
    ] {
        let r = mcp_post((s.addr, "w-1", &token), &[("Origin", origin)], PING);
        assert_eq!(r.status, 403, "{origin}");
    }
    for origin in [
        "http://127.0.0.1:3000",
        "http://localhost:8080",
        "http://[::1]:1",
        "https://localhost",
    ] {
        let r = mcp_post((s.addr, "w-1", &token), &[("Origin", origin)], PING);
        assert_eq!(r.status, 200, "{origin}: {}", r.body);
    }
    // the credential is checked first: a bad one is 401 whatever the origin
    let r = mcp_post(
        (s.addr, "w-1", "nope"),
        &[("Origin", "http://evil.example")],
        PING,
    );
    assert_eq!(r.status, 401);
    // the protocol version header, when sent, must be one this server speaks
    let r = mcp_post(
        (s.addr, "w-1", &token),
        &[("MCP-Protocol-Version", "2025-06-18")],
        PING,
    );
    assert_eq!(r.status, 200);
    let r = mcp_post(
        (s.addr, "w-1", &token),
        &[("MCP-Protocol-Version", "1999-01-01")],
        PING,
    );
    assert_eq!(r.status, 400);
    // a client that cannot take a JSON answer is not served one
    let b = bearer(&token);
    let r = exchange(
        s.addr,
        ("POST", MCP),
        &[
            ("X-Klatch-Member", "w-1"),
            ("Authorization", b.as_str()),
            ("Accept", "text/html"),
        ],
        PING,
    );
    assert_eq!(r.status, 406);
}

#[test]
fn only_post_is_served_on_the_mcp_path_and_sizes_are_limited() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Dir::new();
    let token = issue_credential(&dir, "w-1");
    let s = Server::started(&dir, &[]);
    // no standalone event stream and no session to delete: both say so
    for method in ["GET", "DELETE", "PUT"] {
        let r = exchange(s.addr, (method, MCP), &[], b"");
        assert_eq!(r.status, 405, "{method}");
        assert_eq!(r.header("allow"), Some("POST"));
    }
    let big = vec![b'x'; 1024 * 1024 + 1];
    let r = mcp_post((s.addr, "w-1", &token), &[], &big);
    assert_eq!(r.status, 413);
    let r = exchange(s.addr, ("POST", "/mcp/extra"), &[], b"{}");
    assert_eq!(r.status, 404);
    // the wire routes are still there beside it
    let mut sse = Sse::open(s.addr, "w-1", &token);
    assert_eq!(sse.frame()["type"], "hello");
}

#[test]
fn mcp_requests_count_against_the_connection_cap_of_the_listener() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Dir::new();
    let t = issue_credential(&dir, "w-1");
    let s = Server::started(&dir, &["--max-connections", "2"]);
    let mut a = Sse::open(s.addr, "w-1", &t);
    let mut b = Sse::open(s.addr, "w-1", &t);
    a.frame();
    b.frame();
    let r = mcp_post((s.addr, "w-1", &t), &[], PING);
    assert_eq!(r.status, 503);
    drop(a);
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        let r = mcp_post((s.addr, "w-1", &t), &[], PING);
        if r.status != 503 || Instant::now() > until {
            assert_eq!(r.status, 200, "the slot of the closed connection is freed");
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    drop(b);
}

#[test]
fn a_wait_asked_for_too_long_is_a_json_rpc_error_and_a_short_one_times_out() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Dir::new();
    let t = issue_credential(&dir, "w-1");
    let s = Server::started(&dir, &[]);
    let v = rpc(
        (s.addr, "w-1", &t),
        1,
        "tools/call",
        json!({"name":"klatch_wait","arguments":{"rooms":["lobby"],"timeout":9999}}),
    );
    assert_eq!(v["error"]["code"], -32602, "{v}");
    let r = call(
        (s.addr, "w-1", &t),
        "klatch_wait",
        json!({"rooms":["lobby"],"timeout":1}),
    );
    assert_eq!(r["isError"], false, "{r}");
}

/// Send a `klatch_wait` of the longest bound and give the server a moment to be inside it. The connection is returned
/// open: the caller decides how it ends.
fn start_long_wait(addr: SocketAddr, member: &str, token: &str) -> TcpStream {
    let b = bearer(token);
    let body = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{
        "name":"klatch_wait","arguments":{"rooms":["lobby"],"timeout":55}}})
    .to_string();
    let s = send_request(
        addr,
        ("POST", MCP),
        &[
            ("X-Klatch-Member", member),
            ("Authorization", b.as_str()),
            ("Content-Type", "application/json"),
            ("Accept", "application/json"),
        ],
        body.as_bytes(),
    );
    std::thread::sleep(Duration::from_millis(500));
    s
}

#[test]
fn a_client_that_leaves_mid_wait_frees_its_connection_slot_promptly() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Dir::new();
    let t = issue_credential(&dir, "w-1");
    let s = Server::started(&dir, &["--max-connections", "1"]);
    let wait = start_long_wait(s.addr, "w-1", &t);
    // the only slot is held by the wait
    assert_eq!(mcp_post((s.addr, "w-1", &t), &[], PING).status, 503);
    drop(wait);
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        let r = mcp_post((s.addr, "w-1", &t), &[], PING);
        if r.status == 200 {
            break;
        }
        assert!(
            Instant::now() < until,
            "the slot of the departed client was not freed within 5 s (last status {})",
            r.status
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn sigterm_stops_the_server_promptly_in_the_middle_of_a_wait() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Dir::new();
    let t = issue_credential(&dir, "w-1");
    let mut s = Server::started(&dir, &[]);
    let _wait = start_long_wait(s.addr, "w-1", &t);
    s.signal(libc::SIGTERM);
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        if s.child.try_wait().unwrap().is_some() {
            break;
        }
        assert!(
            Instant::now() < until,
            "the server was still running 5 s after SIGTERM, inside a wait"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

// ---------------------------------------------------------------------------------------------------------------
// replay of a captured request (#2267)
//
// What replay means here: the listener is plain TCP on loopback and the only proof on a request is the bearer
// credential in its headers. A captured request is therefore the credential: resending the identical bytes works
// exactly as long as the credential does, and not a moment longer. There is no nonce, so while the credential is live
// the resent request is taken again (pinned below as a fact, not as a defence).

/// The bytes of one request, as a recording of the wire would hold them.
fn capture(target: (&str, &str), headers: &[(&str, &str)], body: &[u8]) -> Vec<u8> {
    let (method, path) = target;
    let mut head = format!("{method} {path} HTTP/1.1\r\nHost: localhost\r\n");
    for (n, v) in headers {
        head.push_str(&format!("{n}: {v}\r\n"));
    }
    head.push_str(&format!("Content-Length: {}\r\n\r\n", body.len()));
    let mut bytes = head.into_bytes();
    bytes.extend_from_slice(body);
    bytes
}

/// Send recorded bytes on a new connection, unchanged, and read the whole reply.
fn replay(addr: SocketAddr, bytes: &[u8]) -> Reply {
    let mut s = TcpStream::connect(addr).expect("connect");
    s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let _ = s.write_all(bytes);
    let mut r = BufReader::new(s);
    let (status, headers) = read_head(&mut r);
    let mut body = String::new();
    let _ = r.read_to_string(&mut body);
    Reply {
        status,
        headers,
        body,
    }
}

fn revoke(member: &str) {
    let store = klatch::member::custody::open_store(&klatch::member::db_path().unwrap()).unwrap();
    let gateway =
        klatch::gateway::Gateway::new(store, klatch::member::CliClock, klatch::gateway::AllowAll);
    gateway
        .admin_revoke_credential(&klatch::domain::Principal::unattributed("launcher"), member)
        .unwrap();
}

/// A recorded `klatch_post` of `body` by `member`, as bytes.
fn recorded_post(member: &str, token: &str, body: &str) -> Vec<u8> {
    let b = bearer(token);
    let rpc = json!({"jsonrpc":"2.0","id":9,"method":"tools/call",
        "params":{"name":"klatch_post","arguments":{"room":"lobby","body":body}}})
    .to_string();
    capture(
        ("POST", MCP),
        &[
            ("X-Klatch-Member", member),
            ("Authorization", b.as_str()),
            ("Content-Type", "application/json"),
            ("Accept", "application/json, text/event-stream"),
        ],
        rpc.as_bytes(),
    )
}

/// The bodies of `lobby` as a live member sees them.
fn lobby_bodies(who: Who) -> String {
    call(who, "klatch_history", json!({"room": "lobby", "last": 50}))["structuredContent"]
        .to_string()
}

#[test]
fn a_recorded_post_resent_after_its_credential_is_revoked_is_refused_and_posts_nothing() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Dir::new();
    let t1 = issue_credential(&dir, "w-1");
    let t2 = issue_credential(&dir, "w-2");
    let s = Server::started(&dir, &[]);
    for (m, t) in [("w-1", &t1), ("w-2", &t2)] {
        assert_eq!(
            call((s.addr, m, t), "klatch_join", json!({"room": "lobby"}))["isError"],
            false
        );
    }
    let bytes = recorded_post("w-1", &t1, "the original");
    let first = replay(s.addr, &bytes);
    assert_eq!(first.status, 200, "{}", first.body);
    assert!(lobby_bodies((s.addr, "w-2", &t2)).contains("the original"));
    revoke("w-1");
    let again = replay(s.addr, &bytes);
    assert_eq!((again.status, again.body.as_str()), (401, "unauthorized"));
    // exactly one copy of the original is in the room: the replay added none
    assert_eq!(
        lobby_bodies((s.addr, "w-2", &t2))
            .matches("the original")
            .count(),
        1
    );
}

#[test]
fn a_recorded_post_resent_after_its_credential_expired_is_refused_and_posts_nothing() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Dir::new();
    let t1 = issue_credential_for(&dir, "w-1", 3);
    let t2 = issue_credential(&dir, "w-2");
    let s = Server::started(&dir, &[]);
    for (m, t) in [("w-1", &t1), ("w-2", &t2)] {
        assert_eq!(
            call((s.addr, m, t), "klatch_join", json!({"room": "lobby"}))["isError"],
            false
        );
    }
    let bytes = recorded_post("w-1", &t1, "before it expired");
    assert_eq!(replay(s.addr, &bytes).status, 200);
    // the idle time of 3 s is counted from that last use
    std::thread::sleep(Duration::from_millis(3600));
    let again = replay(s.addr, &bytes);
    assert_eq!((again.status, again.body.as_str()), (401, "unauthorized"));
    assert_eq!(
        lobby_bodies((s.addr, "w-2", &t2))
            .matches("before it expired")
            .count(),
        1
    );
}

#[test]
fn a_recorded_request_resent_while_its_credential_is_live_is_answered_again_and_only_the_flood_rule_stops_a_post()
 {
    // FACTS, not a defence: a request carries no nonce or signature, so a bearer credential is all it proves. A
    // recorded read is answered again as often as it is sent. A recorded post is refused when sent again inside the
    // 60 s identical-repeat window, but that is the flood rule of `check_budget` (a one-character change passes, and
    // the window ends); it is not replay protection (SECURITY.md, Replay).
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Dir::new();
    let t1 = issue_credential(&dir, "w-1");
    let t2 = issue_credential(&dir, "w-2");
    let s = Server::started(&dir, &[]);
    for (m, t) in [("w-1", &t1), ("w-2", &t2)] {
        assert_eq!(
            call((s.addr, m, t), "klatch_join", json!({"room": "lobby"}))["isError"],
            false
        );
    }
    let b = bearer(&t1);
    let read = capture(
        ("POST", MCP),
        &[
            ("X-Klatch-Member", "w-1"),
            ("Authorization", b.as_str()),
            ("Content-Type", "application/json"),
            ("Accept", "application/json, text/event-stream"),
        ],
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call",
            "params":{"name":"klatch_history","arguments":{"room":"lobby","last":5}}})
        .to_string()
        .as_bytes(),
    );
    for _ in 0..2 {
        let r = replay(s.addr, &read);
        assert_eq!(r.status, 200, "{}", r.body);
        assert!(!r.body.contains("\"isError\":true"), "{}", r.body);
    }
    let post = recorded_post("w-1", &t1, "said once");
    assert!(!replay(s.addr, &post).body.contains("\"isError\":true"));
    let second = replay(s.addr, &post);
    assert!(
        second.body.contains("same as your message"),
        "{}",
        second.body
    );
    assert_eq!(
        lobby_bodies((s.addr, "w-2", &t2))
            .matches("said once")
            .count(),
        1
    );
    let changed = recorded_post("w-1", &t1, "said once!");
    assert!(!replay(s.addr, &changed).body.contains("\"isError\":true"));
}

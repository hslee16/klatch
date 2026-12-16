//! A thin klatch client over the wire protocol (PROTOCOL.md, version 1): it speaks newline-delimited JSON to
//! `klatch serve --stdio` using the same frame types the gateway does. Over stdio, who you are is decided by the
//! environment the process is started with, never by a request parameter. Over the daemon's Unix socket (`klatch-server
//! daemon`, #102; feature `client-socket`, #1095) the kernel reports the peer and the first request, `identify`, says
//! more (an [`Identity`]). Over `klatch-server http` (feature `client-http`, #1122) a bearer credential and the member name
//! say who you are, and the stream is server-sent events. A frame type or field this version does not know is ignored.

use crate::domain::shown_path;
use crate::protocol::{
    Attribution, ClientFrame, PROTOCOL_VERSION, ServerFrame, decode_server_line, encode_line,
};
use crate::sync::Mutex;
use crate::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use crate::sync::thread;
use serde_json::{Map, Value, json};
use std::collections::HashSet;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

mod methods;
mod records;
mod requests;
#[cfg(all(unix, feature = "client-socket"))]
mod socket;

#[cfg(feature = "client-http")]
mod http;
#[cfg(feature = "client-http")]
pub use http::{HttpFault, HttpOptions};

pub use records::{
    BoundedRead, ClaimInfo, ClaimWaiter, Collected, History, Member, Message, ReviewItem, Verdict,
};
use records::{array_of, message_of, opt_str, str_of};
pub use requests::{ClaimRequest, Handoff, PostRequest, ReadRequest, RefInput};

/// A boxed writer for the session's input, and the action that ends a transport that has no child to wait for.
type Writer = Box<dyn Write + Send>;
type Shutdown = Box<dyn FnOnce() + Send>;

/// Who a connection over a daemon's socket says it is: the `identify` first request of the daemon (#102). Build it
/// with [`Identity::name`], [`Identity::credential`] or [`Identity::none`]. Nothing here is ever printed: a refusal
/// names a code, never the name or the token.
#[derive(Clone, PartialEq, Eq)]
pub struct Identity(Option<Value>);

impl Identity {
    /// A typed name, validated by the daemon as `KLATCH_NAME` is. The member is **unattributed**, as the CLI's is.
    pub fn name(name: &str) -> Self {
        Self(Some(json!({"name": name})))
    }

    /// A member and its credential token (the token only, never the key bundle file). A live credential gives a
    /// **verified** member; a bad one ends the connection with an error, and nothing falls back to a weaker name.
    pub fn credential(member: &str, token: &str) -> Self {
        Self(Some(json!({"member": member, "token": token})))
    }

    /// No `identify`: the member is what the daemon gives a local process nobody registered, `unmapped-process`,
    /// unattributed.
    pub fn none() -> Self {
        Self(None)
    }
}

impl std::fmt::Debug for Identity {
    /// Never the name or the token.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match &self.0 {
            None => "Identity(none)",
            Some(_) => "Identity(..)",
        })
    }
}

/// A failed response. `refusals` are the refusal frames that came with it: a policy refused the call.
#[derive(Debug)]
pub struct ApiError {
    pub code: String,
    pub message: String,
    pub refusals: Vec<(String, String)>,
}

#[derive(Debug)]
pub enum Error {
    /// The session could not be started, or ended before it answered.
    Session(String),
    /// A frame that is not version 1 of the protocol.
    Protocol(String),
    Api(ApiError),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Session(m) | Self::Protocol(m) => f.write_str(m),
            Self::Api(e) => write!(f, "{}: {}", e.code, e.message),
        }
    }
}
impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

/// The ways a session's input ends: its writer, the child to wait for, and the action that ends a transport with no child.
struct Link {
    writer: Option<Writer>,
    child: Option<Child>,
    shutdown: Option<Shutdown>,
}

/// One session with the gateway. Not shared between threads: use one client per thread.
pub struct Client {
    pub member: String,
    pub attribution: String,
    pub clearance: String,
    /// The `klatch serve --stdio` child, when the session is one.
    child: Option<Child>,
    writer: Option<Writer>,
    /// Ends a transport with no child (a socket), once.
    shutdown: Option<Shutdown>,
    frames: Receiver<Option<std::result::Result<ServerFrame, String>>>,
    /// When the latest frame arrived, heartbeats included (#2459); the reader thread sets it.
    last_frame_at: Arc<Mutex<Instant>>,
    next_id: u64,
    refusals: Vec<(String, String)>,
    pending: Vec<Message>,
    /// The `seq` of the latest `caught_up` frame.
    caught_up: Option<u64>,
    /// Rooms subscribed whose `caught_up` has not arrived.
    replaying: HashSet<String>,
    /// Rooms whose stream a refusal naming them ended, until the caller subscribes or unsubscribes again (#2468).
    ended: std::collections::BTreeSet<String>,
    /// Those of `ended` that were still replaying: they never caught up, so `collect` reports no `caught_up`.
    ended_replaying: HashSet<String>,
}

/// The reader thread's body: decode each line of the session's output and send it, then send `None` once at the end.
/// Split out so a test can run it under Shuttle (#406).
#[cfg(shuttle)]
pub(crate) fn pump_frames<R: Read>(
    output: R,
    tx: Sender<Option<std::result::Result<ServerFrame, String>>>,
) {
    pump_frames_stamped(output, tx, &|| {});
}

/// `pump_frames`, calling `arrived` as each frame line is read, before it is sent (#2459).
fn pump_frames_stamped<R: Read>(
    output: R,
    tx: Sender<Option<std::result::Result<ServerFrame, String>>>,
    arrived: &dyn Fn(),
) {
    for line in BufReader::new(output).lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let frame = decode_server_line(&line).map_err(|e| format!("{e:?}"));
        arrived();
        if tx.send(Some(frame)).is_err() {
            return;
        }
    }
    let _ = tx.send(None);
}

fn attribution_text(a: &Attribution) -> String {
    match a {
        Attribution::Verified => "verified",
        Attribution::Unattributed => "unattributed",
    }
    .into()
}

/// How long a child whose input is closed has to exit before it is killed (#2463), as in the Python and TypeScript
/// clients.
const CHILD_END_WAIT: Duration = Duration::from_secs(10);

/// Wait up to `CHILD_END_WAIT` for `child` to exit, then kill it and reap it. The standard library has no wait with a
/// limit, so the child is asked, less and less often, until the time is up.
fn wait_or_kill(child: &mut Child) -> std::io::Result<ExitStatus> {
    let end = Instant::now() + CHILD_END_WAIT;
    let mut pause = Duration::from_millis(1);
    while Instant::now() < end {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        thread::sleep(pause);
        pause = (pause * 2).min(Duration::from_millis(50));
    }
    // a kill that fails is returned: waiting for a child that was not killed could block for ever
    child.kill()?;
    child.wait()
}

impl Client {
    /// Start `binary serve --stdio` with exactly `env` as its environment and read its hello. When the first frame is
    /// not a hello, the child is ended as [`Client::close`] ends it before the error is returned.
    pub fn connect(binary: &Path, env: &[(String, String)]) -> Result<Self> {
        let mut child = Command::new(binary)
            .args(["serve", "--stdio"])
            .env_clear()
            .envs(env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| Error::Session(format!("could not start {}: {e}", shown_path(binary))))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| Error::Session("no output".into()))?;
        let stdin = child.stdin.take().map(|s| Box::new(s) as Writer);
        let link = Link {
            writer: stdin,
            child: Some(child),
            shutdown: None,
        };
        Self::start(stdout, link, &Identity::none())
    }

    /// A session over a transport the caller opened: `reader` carries the gateway's frames, `writer` the requests,
    /// and `shutdown` ends the transport when the session is closed or dropped (a socket has no child to wait
    /// for). The hello is read, then `identity` is sent as the `identify` first request unless it is
    /// [`Identity::none`]. The socket connect of feature `client-socket` is this with a Unix socket.
    pub fn over<R, W>(reader: R, writer: W, shutdown: Shutdown, identity: &Identity) -> Result<Self>
    where
        R: Read + Send + 'static,
        W: Write + Send + 'static,
    {
        let link = Link {
            writer: Some(Box::new(writer)),
            child: None,
            shutdown: Some(shutdown),
        };
        Self::start(reader, link, identity)
    }

    fn start<R: Read + Send + 'static>(reader: R, link: Link, identity: &Identity) -> Result<Self> {
        let Link {
            writer,
            child,
            shutdown,
        } = link;
        let (tx, frames) = channel();
        let last_frame_at = Arc::new(Mutex::new(Instant::now()));
        let stamp = Arc::clone(&last_frame_at);
        thread::spawn(move || {
            pump_frames_stamped(reader, tx, &|| {
                *stamp.lock().unwrap_or_else(|e| e.into_inner()) = Instant::now();
            })
        });
        let mut c = Self {
            member: String::new(),
            attribution: String::new(),
            clearance: String::new(),
            child,
            writer,
            shutdown,
            frames,
            last_frame_at,
            next_id: 0,
            refusals: Vec::new(),
            pending: Vec::new(),
            caught_up: None,
            ended: std::collections::BTreeSet::new(),
            ended_replaying: HashSet::new(),
            replaying: HashSet::new(),
        };
        c.hello()?;
        if let Some(params) = &identity.0 {
            let r = c.request("identify", params.clone())?;
            if let Some(m) = r["member"].as_str() {
                c.member = m.to_string();
            }
            if let Some(a) = r["attribution"].as_str() {
                c.attribution = a.to_string();
            }
        }
        Ok(c)
    }

    fn hello(&mut self) -> Result<()> {
        let c = self;
        match c.frame(Duration::from_secs(10))? {
            Some(ServerFrame::Hello {
                v,
                member,
                attribution,
                clearance,
            }) if v == PROTOCOL_VERSION => {
                c.member = member;
                c.attribution = attribution_text(&attribution);
                c.clearance = clearance;
                Ok(())
            }
            _ => Err(Error::Protocol("the first frame is hello".into())),
        }
    }

    fn frame(&mut self, timeout: Duration) -> Result<Option<ServerFrame>> {
        match self.frames.recv_timeout(timeout) {
            Ok(Some(Ok(frame))) => Ok(Some(frame)),
            Ok(Some(Err(e))) => Err(Error::Protocol(e)),
            Ok(None) | Err(RecvTimeoutError::Disconnected) => {
                Err(Error::Session("the gateway closed the session".into()))
            }
            Err(RecvTimeoutError::Timeout) => Ok(None),
        }
    }

    fn note(&mut self, frame: ServerFrame) {
        match frame {
            ServerFrame::Message {
                seq,
                id,
                sender,
                attribution,
                label,
                body,
                ts,
                kind,
                payload,
                advisory,
                scope,
                refs,
                ..
            } => self.pending.push(Message {
                seq,
                id,
                sender,
                attribution: attribution_text(&attribution),
                label,
                body,
                ts,
                kind,
                payload,
                advisory,
                scope,
                refs,
            }),
            ServerFrame::CaughtUp { room, seq, .. } => {
                self.replaying.remove(&room);
                self.caught_up = Some(seq);
            }
            ServerFrame::Refusal {
                room, rule, reason, ..
            } => {
                if let Some(room) = room {
                    if self.replaying.remove(&room) {
                        self.ended_replaying.insert(room.clone());
                    }
                    self.ended.insert(room);
                }
                self.refusals.push((rule, reason));
            }
            _ => {}
        }
    }

    fn send(&mut self, frame: &ClientFrame) -> Result<()> {
        let writer = self
            .writer
            .as_mut()
            .ok_or_else(|| Error::Session("the session is closed".into()))?;
        writer
            .write_all(encode_line(frame).as_bytes())
            .and_then(|()| writer.flush())
            .map_err(|e| Error::Session(e.to_string()))
    }

    /// Send a request and return its result, or `Error::Api`. Frames that arrive meanwhile are kept.
    pub fn request(&mut self, method: &str, params: Value) -> Result<Value> {
        self.next_id += 1;
        let id = format!("c{}", self.next_id);
        self.refusals.clear();
        self.send(&ClientFrame::Request {
            v: PROTOCOL_VERSION,
            id: id.clone(),
            method: method.into(),
            params,
        })?;
        loop {
            match self.frame(Duration::from_secs(30))? {
                None => return Err(Error::Session("the gateway did not answer".into())),
                Some(ServerFrame::Response {
                    id: rid,
                    ok,
                    result,
                    error,
                    ..
                }) if rid == id => return self.outcome(ok, result, error),
                Some(other) => self.note(other),
            }
        }
    }

    /// The answer to a request: its result, or an `Error::Api` carrying the refusals seen meanwhile.
    fn outcome(
        &mut self,
        ok: bool,
        result: Option<Value>,
        error: Option<crate::protocol::ErrorBody>,
    ) -> Result<Value> {
        if ok {
            return Ok(result.unwrap_or(Value::Null));
        }
        let e = error.unwrap_or(crate::protocol::ErrorBody {
            code: "backend".into(),
            message: String::new(),
        });
        Err(Error::Api(ApiError {
            code: e.code,
            message: e.message,
            refusals: std::mem::take(&mut self.refusals),
        }))
    }

    /// The messages received so far, of every room; with `until_caught_up`, wait first until every room subscribed has
    /// finished its replay (#2413). `caught_up` is the `seq` of the latest `caught_up` frame, or `None` while any
    /// subscribed room is still replaying (so also when `timeout` ran out first).
    pub fn collect(&mut self, until_caught_up: bool, timeout: Duration) -> Result<Collected> {
        let end = Instant::now() + timeout;
        while self.still_waiting_for_caught_up(until_caught_up, end) {
            match self.frame(end.saturating_duration_since(Instant::now()))? {
                Some(f) => self.note(f),
                None => break,
            }
        }
        Ok(Collected {
            messages: std::mem::take(&mut self.pending),
            caught_up: self
                .caught_up
                .filter(|_| self.replaying.is_empty() && self.ended_replaying.is_empty()),
        })
    }

    /// How long ago the latest frame of any kind arrived (a heartbeat counts), or since the session opened when none has
    /// since. Read only and the same in every client (Python `last_frame_age` in seconds, TypeScript `lastFrameAgeMs`): a
    /// long age on a stream that should be carrying heartbeats (PROTOCOL.md, section 6) means a silent dead connection,
    /// and the caller decides how long a silence is too long (#2459).
    pub fn last_frame_age(&self) -> Duration {
        self.last_frame_at
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .elapsed()
    }

    /// Block until a subscribed room pushes a message (true) or `timeout` runs out (false); what was pushed is
    /// dropped, as a caller reads it again with `read`. A stream or a session the gateway refused (a revoked
    /// credential) is an error that says why.
    #[cfg(all(unix, feature = "cli", feature = "cli-gateway"))]
    pub(crate) fn wait_push(&mut self, timeout: Duration) -> Result<bool> {
        let end = Instant::now() + timeout;
        loop {
            if !self.ended.is_empty() {
                return Err(self.refused_stream());
            }
            if !self.pending.is_empty() {
                self.pending.clear();
                return Ok(true);
            }
            match self.frame(end.saturating_duration_since(Instant::now())) {
                Ok(Some(f)) => self.note(f),
                Ok(None) => return Ok(false),
                Err(e) if self.refusals.is_empty() => return Err(e),
                Err(_) => return Err(self.refused_stream()),
            }
        }
    }

    #[cfg(all(unix, feature = "cli", feature = "cli-gateway"))]
    fn refused_stream(&self) -> Error {
        // the gateway's words may hold a caller's, so each is escaped
        let (rule, reason) = self.refusals.last().cloned().unwrap_or_default();
        Error::Session(format!(
            "the gateway ended the stream: {}: {}",
            crate::domain::shown(&rule),
            crate::domain::shown(&reason)
        ))
    }

    /// The rooms whose stream the gateway ended with a refusal naming them (#2468), until the caller subscribes or
    /// unsubscribes that room again. `collect` stops waiting for them and reports no `caught_up` while one never caught up.
    pub fn ended_rooms(&self) -> Vec<String> {
        self.ended.iter().cloned().collect()
    }

    fn forget_ended(&mut self, room: &str) {
        self.ended.remove(room);
        self.ended_replaying.remove(room);
    }

    /// Whether `collect` should keep waiting for the replays to finish before `end`.
    fn still_waiting_for_caught_up(&self, until_caught_up: bool, end: Instant) -> bool {
        let unfinished = !self.replaying.is_empty()
            || (self.caught_up.is_none() && self.ended_replaying.is_empty());
        until_caught_up && unfinished && Instant::now() < end
    }

    /// The next message of a subscription, waiting for it; `None` on timeout.
    pub fn next_message(&mut self, timeout: Duration) -> Result<Option<Message>> {
        let end = Instant::now() + timeout;
        loop {
            if !self.pending.is_empty() {
                return Ok(Some(self.pending.remove(0)));
            }
            match self.frame(end.saturating_duration_since(Instant::now()))? {
                Some(f) => self.note(f),
                None => return Ok(None),
            }
        }
    }

    /// End the session by closing the input; returns the gateway's exit code (-1 when a signal ended it). A child still
    /// running 10 seconds later is killed. Dropping the client ends the child the same way. Over a socket there is no
    /// child: the socket is shut and the daemon's end of the session is awaited (up to 10 seconds), and the answer is 0.
    pub fn close(mut self) -> Result<i32> {
        self.end_input();
        if let Some(child) = self.child.as_mut() {
            return wait_or_kill(child)
                .map(|s| s.code().unwrap_or(-1))
                .map_err(|e| Error::Session(e.to_string()));
        }
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            match self
                .frames
                .recv_timeout(end.saturating_duration_since(Instant::now()))
            {
                Ok(Some(_)) => {}
                Ok(None) | Err(RecvTimeoutError::Disconnected) => return Ok(0),
                Err(RecvTimeoutError::Timeout) => {
                    return Err(Error::Session("the daemon did not end the session".into()));
                }
            }
        }
    }

    /// Close the input: drop the writer, and end a transport that has no child.
    fn end_input(&mut self) {
        drop(self.writer.take());
        if let Some(shutdown) = self.shutdown.take() {
            shutdown();
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.end_input();
        if let Some(child) = self.child.as_mut() {
            let _ = wait_or_kill(child);
        }
    }
}

#[cfg(test)]
mod path_echo_tests {
    use super::*;
    use crate::domain::path_echo_fixture::{clean, nasty_gone};

    /// #1805: the path of the binary comes from the integrator's configuration (a flag, an environment variable) and
    /// may be named in the error; it must not reach a log or a terminal raw.
    #[test]
    fn a_binary_that_cannot_start_is_named_escaped() {
        let e = Client::connect(&nasty_gone().join("klatch"), &[])
            .err()
            .expect("an error");
        assert!(matches!(e, Error::Session(_)));
        clean(&e.to_string());
    }
}

/// #2413: `collect(true, ..)` waits for every subscribed room. The whole session is in the reader before the first
/// call, so nothing here depends on timing: a `collect` that waits for a mark that is not there meets the end of the
/// input and is an error.
#[cfg(test)]
mod caught_up_tests {
    use super::*;

    const WAIT: Duration = Duration::from_secs(5);

    fn ok(n: u32) -> String {
        format!(r#"{{"v":1,"type":"response","id":"c{n}","ok":true,"result":{{"head":0}}}}"#)
    }

    fn refused(n: u32) -> String {
        format!(
            r#"{{"v":1,"type":"response","id":"c{n}","ok":false,"error":{{"code":"not_found","message":"m"}}}}"#
        )
    }

    fn caught(room: &str, seq: u64) -> String {
        format!(r#"{{"v":1,"type":"caught_up","room":"{room}","seq":{seq}}}"#)
    }

    fn said(room: &str, seq: u64) -> String {
        format!(
            r#"{{"v":1,"type":"message","room":"{room}","seq":{seq},"id":"i","sender":"s","attribution":"unattributed","label":"public","body":"x","ts":0}}"#
        )
    }

    fn scripted(lines: &[String]) -> Client {
        let hello = r#"{"v":1,"type":"hello","member":"m","attribution":"unattributed","clearance":"public"}"#;
        let input = format!("{hello}\n{}\n", lines.join("\n"));
        Client::over(
            std::io::Cursor::new(input.into_bytes()),
            std::io::sink(),
            Box::new(|| {}),
            &Identity::none(),
        )
        .unwrap()
    }

    fn seqs(got: &Collected) -> Vec<u64> {
        got.messages.iter().map(|m| m.seq).collect()
    }

    #[test]
    fn a_room_subscribed_after_another_caught_up_is_waited_for() {
        let mut c = scripted(&[ok(1), caught("a", 7), ok(2), said("b", 1), caught("b", 1)]);
        c.subscribe("a", 0).unwrap();
        assert_eq!(c.collect(true, WAIT).unwrap().caught_up, Some(7));
        c.subscribe("b", 0).unwrap();
        let got = c.collect(true, WAIT).unwrap();
        assert_eq!((seqs(&got), got.caught_up), (vec![1], Some(1)));
    }

    #[test]
    fn every_subscribed_room_is_waited_for() {
        let mut c = scripted(&[ok(1), ok(2), caught("a", 7), said("b", 1), caught("b", 1)]);
        c.subscribe("a", 0).unwrap();
        c.subscribe("b", 0).unwrap();
        let got = c.collect(true, WAIT).unwrap();
        assert_eq!((seqs(&got), got.caught_up), (vec![1], Some(1)));
    }

    #[test]
    fn caught_up_is_none_while_a_subscribed_room_is_still_replaying() {
        let mut c = scripted(&[ok(1), ok(2), caught("a", 7)]);
        c.subscribe("a", 0).unwrap();
        c.subscribe("b", 0).unwrap();
        assert!(
            c.next_message(WAIT).is_err(),
            "the input is read to its end"
        );
        assert_eq!(c.collect(false, WAIT).unwrap().caught_up, None);
    }

    #[test]
    fn a_mark_of_the_replaced_stream_does_not_end_the_wait_after_a_resubscribe() {
        let mut c = scripted(&[ok(1), caught("r", 1), ok(2), said("r", 2), caught("r", 2)]);
        c.subscribe("r", 0).unwrap();
        c.subscribe("r", 0).unwrap();
        let got = c.collect(true, WAIT).unwrap();
        assert_eq!((seqs(&got), got.caught_up), (vec![2], Some(2)));
    }

    #[test]
    fn a_room_that_was_unsubscribed_is_not_waited_for() {
        let mut c = scripted(&[ok(1), ok(2), ok(3), caught("b", 3)]);
        c.subscribe("a", 0).unwrap();
        c.unsubscribe("a").unwrap();
        c.subscribe("b", 0).unwrap();
        assert_eq!(c.collect(true, WAIT).unwrap().caught_up, Some(3));
    }

    #[test]
    fn a_refused_subscribe_leaves_nothing_to_wait_for() {
        let mut c = scripted(&[ok(1), caught("a", 7), refused(2)]);
        c.subscribe("a", 0).unwrap();
        c.collect(true, WAIT).unwrap();
        assert!(c.subscribe("no", 0).is_err());
        assert_eq!(c.collect(true, WAIT).unwrap().caught_up, Some(7));
    }

    fn dropped(room: &str) -> String {
        format!(
            r#"{{"v":1,"type":"refusal","room":"{room}","rule":"stream.backend","reason":"store failed"}}"#
        )
    }

    #[test]
    fn a_room_whose_stream_was_refused_before_caught_up_is_not_waited_for_and_is_reported() {
        let mut c = scripted(&[ok(1), ok(2), caught("a", 7), dropped("b")]);
        c.subscribe("a", 0).unwrap();
        c.subscribe("b", 0).unwrap();
        let started = Instant::now();
        let got = c.collect(true, WAIT).unwrap();
        assert!(started.elapsed() < WAIT, "the wait ended with the refusal");
        assert_eq!(got.caught_up, None, "a room never caught up");
        assert_eq!(c.ended_rooms(), vec!["b".to_string()]);
    }

    /// A reader fed line by line from the test, so a frame arrives exactly when the test says (#2459).
    struct Fed(std::sync::mpsc::Receiver<Vec<u8>>, Vec<u8>);

    impl Read for Fed {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if self.1.is_empty() {
                match self.0.recv() {
                    Ok(bytes) => self.1 = bytes,
                    Err(_) => return Ok(0),
                }
            }
            let n = buf.len().min(self.1.len());
            buf[..n].copy_from_slice(&self.1[..n]);
            self.1.drain(..n);
            Ok(n)
        }
    }

    #[test]
    fn last_frame_age_grows_while_silent_and_resets_on_a_heartbeat() {
        let (tx, rx) = std::sync::mpsc::channel();
        let hello = r#"{"v":1,"type":"hello","member":"m","attribution":"unattributed","clearance":"public"}"#;
        tx.send(format!("{hello}\n").into_bytes()).unwrap();
        let mut c = Client::over(
            Fed(rx, Vec::new()),
            std::io::sink(),
            Box::new(|| {}),
            &Identity::none(),
        )
        .unwrap();
        assert!(c.last_frame_age() < WAIT);
        std::thread::sleep(Duration::from_millis(600));
        assert!(
            c.last_frame_age() >= Duration::from_millis(600),
            "nothing arrived, so the age grew"
        );
        tx.send(b"{\"v\":1,\"type\":\"heartbeat\",\"ts\":0}\n".to_vec())
            .unwrap();
        assert!(
            c.next_message(Duration::from_millis(100))
                .unwrap()
                .is_none()
        );
        assert!(
            c.last_frame_age() < Duration::from_millis(500),
            "a frame arrived, so the age restarted"
        );
    }

    #[test]
    fn a_refusal_without_a_room_ends_no_wait() {
        let refusal = r#"{"v":1,"type":"refusal","rule":"stream.backend","reason":"x"}"#;
        let mut c = scripted(&[ok(1), refusal.to_string(), caught("a", 7)]);
        c.subscribe("a", 0).unwrap();
        assert_eq!(c.collect(true, WAIT).unwrap().caught_up, Some(7));
        assert!(c.ended_rooms().is_empty());
    }

    #[test]
    fn subscribing_or_unsubscribing_a_room_clears_its_ended_mark() {
        let mut c = scripted(&[
            ok(1),
            dropped("b"),
            ok(2),
            caught("b", 4),
            ok(3),
            dropped("c"),
            ok(4),
        ]);
        c.subscribe("b", 0).unwrap();
        c.collect(true, WAIT).unwrap();
        assert_eq!(c.ended_rooms(), vec!["b".to_string()]);
        c.subscribe("b", 0).unwrap();
        assert!(c.ended_rooms().is_empty());
        assert_eq!(c.collect(true, WAIT).unwrap().caught_up, Some(4));
        c.subscribe("c", 0).unwrap();
        c.collect(true, WAIT).unwrap();
        assert_eq!(c.ended_rooms(), vec!["c".to_string()]);
        c.unsubscribe("c").unwrap();
        assert!(c.ended_rooms().is_empty());
    }
}

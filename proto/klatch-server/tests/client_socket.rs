//! The client libraries over the daemon's Unix socket (#1095), Rust side. The daemon (`klatch-server daemon --socket
//! PATH`, #102) is a child process against a throwaway store and a short socket directory under /tmp.
//!
//! Two things are verified. First, the conformance scenario of `klatch/tests/client_scenario` (the same steps and
//! assertions `klatch/tests/client.rs` runs over `klatch serve --stdio`) runs unchanged over the socket: `home()` and
//! `connect()` below are the only difference, so the same events and sequence numbers are required of both transports.
//! Second, what only a socket has: the identity argument (a typed name, a credential, none), a refused identity, a
//! socket nobody listens on, and a close that shuts the socket instead of waiting for a child.

#![cfg(unix)]

#[path = "../../klatch/tests/common/orphan_guard.rs"]
mod orphan_guard;
use klatch::client::{Client, Error, Identity, PostRequest};
use orphan_guard::Guarded;
use std::os::unix::fs::DirBuilderExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

#[path = "../../klatch/tests/client_scenario/mod.rs"]
mod client_scenario;

/// What the hello says of a member here: a typed name is unattributed.
pub const ATTRIBUTION: &str = "unattributed";

static N: AtomicU32 = AtomicU32::new(0);
/// Issuing a credential reads the environment of this process: one test at a time may set it.
static ENV: Mutex<()> = Mutex::new(());

/// A throwaway store with its own daemon, started on first use. The directory is short because a socket path is.
pub struct Home {
    dir: PathBuf,
    daemon: Mutex<Option<Child>>,
}

impl Home {
    fn new() -> Home {
        let n = N.fetch_add(1, Ordering::SeqCst);
        let dir = PathBuf::from(format!("/tmp/kc{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for sub in ["", "h", "s"] {
            std::fs::DirBuilder::new()
                .mode(0o700)
                .create(dir.join(sub))
                .unwrap();
        }
        Home {
            dir,
            daemon: Mutex::new(None),
        }
    }

    fn sock(&self) -> PathBuf {
        self.dir.join("s").join("d.sock")
    }

    fn log(&self) -> PathBuf {
        self.dir.join("err.log")
    }

    /// Start the daemon once and wait until it says it listens.
    fn socket(&self) -> PathBuf {
        let home = self.dir.join("h");
        let mut command = Command::new(env!("CARGO_BIN_EXE_klatch-server"));
        command
            .args(["daemon", "--socket"])
            .arg(self.sock())
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", &home)
            .env("KLATCH_HOME", &home)
            .env("KLATCH_KEY_DIR", home.join("keys"));
        self.socket_of(command, Duration::from_secs(30))
    }

    /// [`Home::socket`] with the program to start as the daemon and how long it may take to listen.
    fn socket_of(&self, mut command: Command, wait: Duration) -> PathBuf {
        let mut daemon = self.daemon.lock().unwrap();
        if daemon.is_none() {
            let child = command
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::from(std::fs::File::create(self.log()).unwrap()))
                .spawn()
                .guarded()
                .expect("start klatch-server");
            let pid = child.id();
            *daemon = Some(child);
            let until = Instant::now() + wait;
            loop {
                let said = std::fs::read_to_string(self.log())
                    .map(|l| l.contains("daemon listening on"))
                    .unwrap_or(false);
                if said && std::os::unix::net::UnixStream::connect(self.sock()).is_ok() {
                    break;
                }
                assert!(
                    Instant::now() < until,
                    "the daemon (pid {pid}) never listened; its stderr was:\n{}",
                    std::fs::read_to_string(self.log()).unwrap_or_default()
                );
                std::thread::sleep(Duration::from_millis(25));
            }
        }
        self.sock()
    }

    /// Stop the daemon now (its connections close).
    fn stop(&self) {
        // `drop` comes here while a failed start unwinds, with the lock poisoned: a second panic would abort the whole
        // test run, lose the first one's message and leave the daemon running (#2491)
        let daemon = self.daemon.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(mut child) = daemon {
            unsafe {
                libc::kill(child.id() as libc::pid_t, libc::SIGKILL);
            }
            let _ = child.wait();
        }
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        self.stop();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

pub fn home() -> Home {
    Home::new()
}

/// A member of the store, over the daemon's socket, by a typed name.
pub fn connect(h: &Home, name: &str) -> Client {
    Client::connect_socket(&h.socket(), &Identity::name(name)).unwrap()
}

fn api(e: Error) -> klatch::client::ApiError {
    match e {
        Error::Api(a) => a,
        other => panic!("not an api error: {other}"),
    }
}

/// Issue a credential for `member` in the store of `h` (the caller holds ENV).
fn issue_credential(h: &Home, member: &str) -> String {
    issue_credential_for(h, member, 3600)
}

/// [`issue_credential`] with a life of `ttl` seconds (also the idle timeout).
fn issue_credential_for(h: &Home, member: &str, ttl: i64) -> String {
    let store_home = h.dir.join("h");
    unsafe {
        std::env::set_var("KLATCH_HOME", &store_home);
        std::env::set_var("KLATCH_KEY_DIR", store_home.join("keys"));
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
    gateway
        .admin_issue_credential(&klatch::domain::Principal::unattributed("launcher"), &spec)
        .unwrap()
        .to_text()
        .to_string()
}

#[test]
fn a_daemon_that_does_not_start_fails_with_why_and_is_not_left_running() {
    // a stand-in that never listens; `exec`, so the pid is the sleep's own and no shell is left behind
    let mut stand_in = Command::new("sh");
    stand_in.args(["-c", "exec sleep 60"]);
    let h = home();
    let dir = h.dir.clone();
    // the home is dropped by the unwinding of the failed start, as in any test that uses it
    let failed = std::thread::spawn(move || h.socket_of(stand_in, Duration::ZERO)).join();
    let said = failed.expect_err("a start that cannot succeed");
    let said = said.downcast_ref::<String>().expect("a message");
    assert!(said.contains("never listened"), "{said}");
    let pid: libc::pid_t = said
        .split("(pid ")
        .nth(1)
        .and_then(|rest| rest.split(')').next())
        .and_then(|pid| pid.parse().ok())
        .unwrap_or_else(|| panic!("no pid in: {said}"));
    // signal 0 only asks whether the process is there (a killed child that was not reaped still is)
    assert_eq!(
        unsafe { libc::kill(pid, 0) },
        -1,
        "the stand-in {pid} is left"
    );
    assert!(!dir.exists(), "{} is left", dir.display());
}

#[test]
fn a_typed_name_is_the_member_and_unattributed_after_the_handshake() {
    let h = home();
    let mut a = connect(&h, "alice");
    assert_eq!(
        (
            a.member.as_str(),
            a.attribution.as_str(),
            a.clearance.as_str()
        ),
        ("alice", "unattributed", "public")
    );
    a.post(PostRequest::new("r", "hi")).unwrap();
    let ms = a.history("r", Some(5), None).unwrap().messages;
    assert_eq!(ms[0].sender, "alice");
}

#[test]
fn no_identity_is_the_unmapped_process_the_daemon_gives_every_local_process() {
    let h = home();
    let a = Client::connect_socket(&h.socket(), &Identity::none()).unwrap();
    assert_eq!(
        (a.member.as_str(), a.attribution.as_str()),
        ("unmapped-process", "unattributed")
    );
}

#[test]
fn a_credential_gives_a_verified_member() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let h = home();
    let token = issue_credential(&h, "w-1");
    let sock = h.socket();
    let mut w = Client::connect_socket(&sock, &Identity::credential("w-1", &token)).unwrap();
    assert_eq!(
        (w.member.as_str(), w.attribution.as_str()),
        ("w-1", "verified")
    );
    w.post(PostRequest::new("r", "from a worker")).unwrap();
    let seen = w.history("r", Some(5), None).unwrap().messages;
    assert_eq!(seen[0].attribution, "verified");
    // a wrong token, or another member's name with this token, ends the connection: the error names the code
    // and never repeats the token
    for bad in [
        Identity::credential("w-1", &"0".repeat(64)),
        Identity::credential("w-2", &token),
    ] {
        let e = Client::connect_socket(&sock, &bad).map(|_| ()).unwrap_err();
        let a = api(e);
        assert_eq!(a.code, "identity.refused");
        assert!(!a.message.contains(&token), "{}", a.message);
    }
}

#[test]
fn a_bad_typed_name_is_refused_and_the_error_never_echoes_it() {
    let h = home();
    let sock = h.socket();
    for bad in ["admin", "a b", "x/y"] {
        let e = Client::connect_socket(&sock, &Identity::name(bad))
            .map(|_| ())
            .unwrap_err();
        let a = api(e);
        assert_eq!(a.code, "identity.refused");
        assert!(!a.message.contains(bad), "{}", a.message);
    }
}

#[test]
fn a_socket_nobody_listens_on_is_a_session_error_and_close_shuts_the_socket() {
    let h = home();
    let missing = h.dir.join("s").join("nobody.sock");
    let e = Client::connect_socket(&missing, &Identity::name("alice"))
        .map(|_| ())
        .unwrap_err();
    assert!(matches!(e, Error::Session(_)), "{e}");
    let a = connect(&h, "alice");
    assert_eq!(a.close().unwrap(), 0);
    // the daemon is still up and a later connection works
    let mut b = connect(&h, "bob");
    b.post(PostRequest::new("r", "after")).unwrap();
}

#[test]
fn the_daemon_ending_the_session_is_a_session_error_not_a_hang() {
    let h = home();
    let mut a = connect(&h, "alice");
    a.post(PostRequest::new("r", "x")).unwrap();
    h.stop();
    let e = a.post(PostRequest::new("r", "y")).unwrap_err();
    assert!(matches!(e, Error::Session(_)), "{e}");
}

// ---------------------------------------------------------------------------------------------------------------
// replay of a captured exchange (#2267)
//
// The socket proves a credential once, in the `identify` request that opens a connection; the requests after it carry
// nothing. A captured exchange is that `identify` plus the requests after it, so replaying it on a new connection is
// refused exactly when the credential is: the `identify` fails and the connection is closed before anything after it
// is read. (A typed name or no identity proves nothing, so its replay needs no test: it never had authority.)

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;

/// The lines of a recorded exchange: `identify` as the member, then one post.
fn recorded_exchange(member: &str, token: &str, body: &str) -> Vec<u8> {
    let identify = serde_json::json!({"v":1,"type":"request","id":"i1","method":"identify",
        "params":{"member":member,"token":token}});
    let post = serde_json::json!({"v":1,"type":"request","id":"p1","method":"post",
        "params":{"room":"r","body":body}});
    format!("{identify}\n{post}\n").into_bytes()
}

/// Send recorded bytes on a new connection, unchanged, and read every line the daemon answers until it closes.
fn replay_on(sock: &std::path::Path, bytes: &[u8]) -> Vec<serde_json::Value> {
    let mut s = UnixStream::connect(sock).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let _ = s.write_all(bytes);
    let _ = s.shutdown(std::net::Shutdown::Write);
    BufReader::new(s)
        .lines()
        .map_while(Result::ok)
        .filter_map(|l| serde_json::from_str(&l).ok())
        .collect()
}

fn answer<'a>(frames: &'a [serde_json::Value], id: &str) -> Option<&'a serde_json::Value> {
    frames.iter().find(|f| f["id"] == id)
}

fn bodies_of(h: &Home) -> Vec<String> {
    let mut b = connect(h, "bob");
    b.history("r", Some(50), None)
        .unwrap()
        .messages
        .into_iter()
        .map(|m| m.body)
        .collect()
}

#[test]
fn a_recorded_exchange_replayed_after_its_credential_is_revoked_is_refused_and_posts_nothing() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let h = home();
    let token = issue_credential(&h, "w-1");
    let sock = h.socket();
    let bytes = recorded_exchange("w-1", &token, "the original");
    let first = replay_on(&sock, &bytes);
    assert_eq!(answer(&first, "i1").unwrap()["ok"], true, "{first:?}");
    assert_eq!(answer(&first, "p1").unwrap()["ok"], true, "{first:?}");
    let store = klatch::member::custody::open_store(&klatch::member::db_path().unwrap()).unwrap();
    let gateway =
        klatch::gateway::Gateway::new(store, klatch::member::CliClock, klatch::gateway::AllowAll);
    gateway
        .admin_revoke_credential(&klatch::domain::Principal::unattributed("launcher"), "w-1")
        .unwrap();
    drop(gateway);
    let again = replay_on(&sock, &bytes);
    assert_eq!(answer(&again, "i1").unwrap()["ok"], false, "{again:?}");
    assert_eq!(
        answer(&again, "i1").unwrap()["error"]["code"],
        "identity.refused"
    );
    assert!(answer(&again, "p1").is_none(), "{again:?}");
    assert!(!format!("{again:?}").contains(&token));
    assert_eq!(bodies_of(&h), vec!["the original".to_string()]);
}

#[test]
fn a_recorded_exchange_replayed_after_its_credential_expired_is_refused_and_posts_nothing() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let h = home();
    let token = issue_credential_for(&h, "w-1", 3);
    let sock = h.socket();
    let bytes = recorded_exchange("w-1", &token, "before it expired");
    let first = replay_on(&sock, &bytes);
    assert_eq!(answer(&first, "p1").unwrap()["ok"], true, "{first:?}");
    // the idle time of 3 s is counted from that last use
    std::thread::sleep(Duration::from_millis(3600));
    let again = replay_on(&sock, &bytes);
    assert_eq!(answer(&again, "i1").unwrap()["ok"], false, "{again:?}");
    assert!(answer(&again, "p1").is_none(), "{again:?}");
    assert_eq!(bodies_of(&h), vec!["before it expired".to_string()]);
}

#[test]
fn a_recorded_exchange_replayed_while_its_credential_is_live_is_accepted_again() {
    // A FACT, not a defence: the `identify` carries no nonce, so a bearer credential recorded off the socket opens
    // a new connection while it lives. The same body again inside 60 s is stopped only by the flood rule (SECURITY.md).
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let h = home();
    let token = issue_credential(&h, "w-1");
    let sock = h.socket();
    let bytes = recorded_exchange("w-1", &token, "said once");
    let first = replay_on(&sock, &bytes);
    let second = replay_on(&sock, &bytes);
    for frames in [&first, &second] {
        assert_eq!(answer(frames, "i1").unwrap()["ok"], true, "{frames:?}");
        assert_eq!(
            answer(frames, "i1").unwrap()["result"]["attribution"],
            "verified",
            "{frames:?}"
        );
    }
    assert_eq!(answer(&first, "p1").unwrap()["ok"], true);
    assert_eq!(answer(&second, "p1").unwrap()["ok"], false);
    assert_eq!(bodies_of(&h), vec!["said once".to_string()]);
}

/// The next `response` with `id` on an open connection, other frames skipped.
fn response_on(r: &mut BufReader<UnixStream>, id: &str) -> serde_json::Value {
    loop {
        let mut line = String::new();
        assert!(r.read_line(&mut line).unwrap() > 0, "closed before {id}");
        let v: serde_json::Value = serde_json::from_str(&line).unwrap();
        if v["type"] == "response" && v["id"] == id {
            return v;
        }
    }
}

#[test]
fn an_open_connection_stays_refused_after_its_credential_is_revoked_and_reissued() {
    // the daemon has no connection age limit, so nothing else would end this session (#2344)
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let h = home();
    let token = issue_credential(&h, "w-1");
    let mut out = UnixStream::connect(h.socket()).unwrap();
    out.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let mut read = BufReader::new(out.try_clone().unwrap());
    out.write_all(&recorded_exchange("w-1", &token, "the original"))
        .unwrap();
    assert_eq!(response_on(&mut read, "i1")["ok"], true);
    assert_eq!(response_on(&mut read, "p1")["ok"], true);

    let store = klatch::member::custody::open_store(&klatch::member::db_path().unwrap()).unwrap();
    let gateway =
        klatch::gateway::Gateway::new(store, klatch::member::CliClock, klatch::gateway::AllowAll);
    gateway
        .admin_revoke_credential(&klatch::domain::Principal::unattributed("launcher"), "w-1")
        .unwrap();
    drop(gateway);
    let _new = issue_credential(&h, "w-1");

    let post = serde_json::json!({"v":1,"type":"request","id":"p2","method":"post",
        "params":{"room":"r","body":"from the old connection"}});
    // the daemon may already have ended the idle connection on its own tick (#2502): then the write finds it closed and
    // the answer is the end of the connection; if not, the post is refused. It never succeeds.
    let _ = writeln!(out, "{post}");
    loop {
        let mut line = String::new();
        if read.read_line(&mut line).unwrap_or(0) == 0 {
            break;
        }
        let v: serde_json::Value = serde_json::from_str(&line).unwrap();
        if v["type"] == "response" && v["id"] == "p2" {
            assert_eq!(v["ok"], false, "{v}");
            break;
        }
    }
    assert_eq!(bodies_of(&h), vec!["the original".to_string()]);
}

#[test]
fn an_idle_connection_is_ended_by_the_daemon_when_its_credential_is_revoked() {
    // nothing is sent after the identify and nothing is polled: the daemon looks at the credential on its own tick and
    // ends the session, so a connection with no age limit does not outlive its credential (#2502)
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let h = home();
    let token = issue_credential(&h, "w-1");
    let mut out = UnixStream::connect(h.socket()).unwrap();
    out.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let mut read = BufReader::new(out.try_clone().unwrap());
    out.write_all(&recorded_exchange("w-1", &token, "the original"))
        .unwrap();
    assert_eq!(response_on(&mut read, "i1")["ok"], true);
    assert_eq!(response_on(&mut read, "p1")["ok"], true);

    let store = klatch::member::custody::open_store(&klatch::member::db_path().unwrap()).unwrap();
    let gateway =
        klatch::gateway::Gateway::new(store, klatch::member::CliClock, klatch::gateway::AllowAll);
    gateway
        .admin_revoke_credential(&klatch::domain::Principal::unattributed("launcher"), "w-1")
        .unwrap();
    drop(gateway);

    let mut seen = Vec::new();
    loop {
        let mut line = String::new();
        // an end of the connection is the read returning nothing; a connection kept open fails the read at its timeout
        let n = read.read_line(&mut line).expect("the daemon kept it open");
        if n == 0 {
            break;
        }
        seen.push(serde_json::from_str::<serde_json::Value>(&line).unwrap());
    }
    assert!(
        seen.iter()
            .any(|f| f["type"] == "refusal" && f["rule"] == "credential" && f["request"].is_null()),
        "{seen:?}"
    );
}

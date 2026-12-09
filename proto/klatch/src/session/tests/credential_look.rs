//! #2502: an idle session looks at the credential it proved, on a tick, and ends when that credential ended (revoked,
//! replaced, expired, or ended by its own session end), without waiting for its next request or poll. A look that
//! answers `Busy` says neither, so the session is held and looks again; a credential that is still valid is never ended;
//! and the look is taken at most once per `credential_look`, however short the session's tick is.

use super::*;
use crate::gateway::CredentialSpec;
use crate::session::Backend;
use std::cell::Cell;
use std::io::{BufReader, Write};
use std::rc::Rc;
use std::time::{Duration, Instant};

struct Clock(Rc<Cell<i64>>);

impl crate::gateway::Clock for Clock {
    fn now(&self) -> i64 {
        self.0.get()
    }
}

fn config() -> SessionConfig {
    SessionConfig {
        poll: Duration::from_millis(5),
        heartbeat: Duration::from_millis(5),
        credential_look: Duration::from_millis(20),
        ..Default::default()
    }
}

fn spec() -> CredentialSpec<'static> {
    CredentialSpec {
        member: "w-1",
        clearance: "internal",
        ttl: 600,
        max_life: None,
        parent: None,
    }
}

struct Rig {
    g: Gateway<SqliteStore>,
    now: Rc<Cell<i64>>,
}

fn rig() -> Rig {
    let now = Rc::new(Cell::new(1_000));
    let g = Gateway::new(
        SqliteStore::open_in_memory().unwrap(),
        Clock(now.clone()),
        AllowAll,
    );
    Rig { g, now }
}

impl Rig {
    /// A principal that proved the credential issued now.
    fn session_of_a_new_credential(&self) -> Principal {
        let token = self.g.admin_issue_credential(&alice(), &spec()).unwrap();
        self.g.verify_credential("w-1", &token).unwrap()
    }
}

#[derive(Clone, Copy, Debug)]
enum Ending {
    AdminRevoke,
    OwnSessionEnd,
    Expiry,
    Reissue,
}

const ENDINGS: [Ending; 4] = [
    Ending::AdminRevoke,
    Ending::OwnSessionEnd,
    Ending::Expiry,
    Ending::Reissue,
];

/// The gateway, except that its look at a credential is counted, can answer `Busy` for its first looks, and runs `on_look`
/// (what the human does while the session is idle) before it answers.
struct Lookout<'a> {
    g: &'a Gateway<SqliteStore>,
    looks: Cell<u32>,
    busy_for: u32,
    on_look: &'a dyn Fn(u32),
}

impl Backend for Lookout<'_> {
    fn now(&self) -> i64 {
        self.g.now()
    }
    fn change_token(&self) -> Option<u64> {
        Backend::change_token(self.g)
    }
    fn head(&self, who: &Principal, room: &str) -> Result<i64> {
        Backend::head(self.g, who, room)
    }
    fn ack(&self, who: &Principal, room: &str, seq: i64) -> Result<()> {
        Backend::ack(self.g, who, room, seq)
    }
    fn poll(
        &self,
        sub: &mut crate::gateway::Subscription,
        who: &Principal,
        max: usize,
    ) -> Result<crate::gateway::Batch> {
        Backend::poll(self.g, sub, who, max)
    }
    fn handle(&self, who: &Principal, call: super::super::methods::Call) -> Vec<ServerFrame> {
        Backend::handle(self.g, who, call)
    }
    fn verify_credential(&self, member: &str, token: &str) -> Result<Principal> {
        Backend::verify_credential(self.g, member, token)
    }
    fn note_member_fixed(&self, who: &Principal) {
        Backend::note_member_fixed(self.g, who);
    }
    fn check_credential(&self, who: &Principal) -> Result<()> {
        let n = self.looks.get() + 1;
        self.looks.set(n);
        assert!(n < 5_000, "the session never ended");
        if n <= self.busy_for {
            return Err(Error::Busy("locked".into()));
        }
        (self.on_look)(n);
        Backend::check_credential(self.g, who)
    }
}

/// An output whose consumer goes away after it has taken this many lines.
struct GoneAfter(Rc<Cell<u32>>, Vec<u8>);

impl Write for GoneAfter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.0.get() == 0 {
            return Err(std::io::ErrorKind::BrokenPipe.into());
        }
        if buf.ends_with(b"\n") {
            self.0.set(self.0.get() - 1);
        }
        self.1.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn decode(out: &[u8]) -> Vec<ServerFrame> {
    String::from_utf8(out.to_vec())
        .unwrap()
        .lines()
        .map(|l| decode_server_line(l).unwrap())
        .collect()
}

/// Run an idle session of `who` over `backend`: its input stays open and nothing is ever sent, so only an end the session
/// itself decides on, or `lines` heartbeats written, stops it.
fn idle(backend: &Lookout, who: &Principal, lines: u32) -> (std::io::Result<()>, Vec<ServerFrame>) {
    let (reader, keep_open) = std::io::pipe().unwrap();
    let (rx, _reader) = crate::session::input::spawn_reader(BufReader::new(reader));
    let mut out = crate::session::Out::new(GoneAfter(Rc::new(Cell::new(lines)), Vec::new()));
    let config = config();
    let ended = Session::over(backend, who, &config).run(&rx, &mut out);
    let frames = decode(&out.w.1);
    // the input was open all along: the writer end is let go only now
    drop(keep_open);
    (ended, frames)
}

fn end(r: &Rig, how: Ending, who: &Principal) {
    match how {
        Ending::AdminRevoke => r.g.admin_revoke_credential(&alice(), "w-1").unwrap(),
        Ending::OwnSessionEnd => assert!(r.g.end_credential(who).unwrap()),
        Ending::Expiry => r.now.set(r.now.get() + 601),
        Ending::Reissue => {
            r.g.admin_revoke_credential(&alice(), "w-1").unwrap();
            r.session_of_a_new_credential();
        }
    }
}

fn credential_refusals(frames: &[ServerFrame]) -> usize {
    frames
        .iter()
        .filter(|f| matches!(f, ServerFrame::Refusal { request: None, rule, .. } if rule == "credential"))
        .count()
}

#[test]
fn an_idle_session_ends_with_a_refusal_when_its_credential_ended_however_it_ended() {
    for how in ENDINGS {
        let r = rig();
        let who = r.session_of_a_new_credential();
        let on_look = |n: u32| {
            if n == 3 {
                end(&r, how, &who);
            }
        };
        let lookout = Lookout {
            g: &r.g,
            looks: Cell::new(0),
            busy_for: 0,
            on_look: &on_look,
        };
        // a hundred lines is far more than the session needs: it must end by itself, not by its output
        let (ended, frames) = idle(&lookout, &who, 100);
        assert!(ended.is_ok(), "{how:?}: {ended:?}");
        assert_eq!(credential_refusals(&frames), 1, "{how:?}: {frames:?}");
        assert_eq!(lookout.looks.get(), 3, "{how:?}: it looked again after");
    }
}

#[test]
fn a_busy_look_ends_nothing_and_is_taken_again() {
    let r = rig();
    let who = r.session_of_a_new_credential();
    let on_look = |n: u32| {
        if n == 6 {
            end(&r, Ending::AdminRevoke, &who);
        }
    };
    let lookout = Lookout {
        g: &r.g,
        looks: Cell::new(0),
        busy_for: 3,
        on_look: &on_look,
    };
    let (ended, frames) = idle(&lookout, &who, 100_000);
    assert!(ended.is_ok(), "{ended:?}");
    assert_eq!(credential_refusals(&frames), 1, "{frames:?}");
    assert_eq!(lookout.looks.get(), 6);
}

#[test]
fn a_credential_that_is_still_valid_is_never_ended_and_is_looked_at_once_per_period() {
    let r = rig();
    let who = r.session_of_a_new_credential();
    let nothing = |_: u32| {};
    let lookout = Lookout {
        g: &r.g,
        looks: Cell::new(0),
        busy_for: 0,
        on_look: &nothing,
    };
    let started = Instant::now();
    // the consumer goes away after about 300 ms of heartbeats (one every 5 ms)
    let (ended, frames) = idle(&lookout, &who, 60);
    let took = started.elapsed();
    assert_eq!(
        ended.unwrap_err().kind(),
        std::io::ErrorKind::BrokenPipe,
        "the session was ended by something other than its output"
    );
    assert_eq!(credential_refusals(&frames), 0, "{frames:?}");
    // a look every 20 ms: far fewer than one per 5 ms tick, which is what an unthrottled look would take
    let looks = u128::from(lookout.looks.get());
    assert!(looks >= 3, "{looks} looks in {took:?}");
    assert!(
        looks <= took.as_millis() / 20 + 2,
        "{looks} looks in {took:?}"
    );
}

#[test]
fn a_principal_that_proved_no_credential_costs_no_look() {
    let r = rig();
    let nothing = |_: u32| {};
    let lookout = Lookout {
        g: &r.g,
        looks: Cell::new(0),
        busy_for: 0,
        on_look: &nothing,
    };
    let (ended, _) = idle(&lookout, &alice(), 30);
    assert_eq!(ended.unwrap_err().kind(), std::io::ErrorKind::BrokenPipe);
    assert_eq!(lookout.looks.get(), 0);
}

#[test]
fn a_session_with_requests_waiting_is_not_cut_off_by_the_look_and_the_gateway_still_judges_them() {
    // the look is for the idle tick: a request is checked by the gateway itself, which keeps the acts a session end
    // makes after its own credential ended (AFTER_END in tests/zero_trust.rs) possible
    let r = rig();
    let who = r.session_of_a_new_credential();
    assert!(r.g.end_credential(&who).unwrap());
    let nothing = |_: u32| {};
    let lookout = Lookout {
        g: &r.g,
        looks: Cell::new(0),
        busy_for: 0,
        on_look: &nothing,
    };
    let line = format!("{}\n", req("p", "post", json!({"room":"r","body":"late"})));
    let (rx, reader) = crate::session::input::spawn_reader(Cursor::new(line));
    reader.join().unwrap();
    let mut out = Vec::new();
    let config = config();
    Session::over(&lookout, &who, &config)
        .run(&rx, &mut crate::session::Out::new(&mut out))
        .unwrap();
    let frames = decode(&out);
    // refused by the gateway (a request was asked), and the session ended with its input
    assert_eq!(lookout.looks.get(), 0);
    assert!(!response(&frames, "p").0, "{frames:?}");
}

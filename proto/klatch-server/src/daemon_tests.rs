//! The daemon tests (#1633, split from `daemon.rs`).

use super::accept::next_connection_with;
use super::first::{first_line, first_line_within};
use super::peer::{PeerCred, WrongUid};
use super::*;

/// #1640: with a cap of one, a connection whose handler panics must give its slot back, the accept loop must go on,
/// and the loop must end normally at stop. Every connect and read has a deadline.
#[test]
fn a_daemon_handler_that_panics_gives_its_slot_back_and_the_loop_goes_on() {
    let dir = TestDir::new("panic");
    let path = dir.0.join("d.sock");
    let listener = UnixListener::bind(&path).unwrap();
    listener.set_nonblocking(true).unwrap();
    let stop = AtomicBool::new(false);
    let first = AtomicBool::new(true);
    let mut said = String::new();
    std::thread::scope(|scope| {
        let loop_ended = scope.spawn(|| {
            accept_loop(&listener, &stop, (own_uid(), 1), &|mut s, _| {
                if first.swap(false, Ordering::SeqCst) {
                    panic!("a handler fault");
                }
                let _ = s.write_all(b"ok");
            });
        });
        let ask = || {
            let mut c = UnixStream::connect(&path).unwrap();
            c.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let mut out = Vec::new();
            let _ = c.read_to_end(&mut out);
            String::from_utf8_lossy(&out).into_owned()
        };
        let _ = ask();
        let until = std::time::Instant::now() + Duration::from_secs(10);
        while std::time::Instant::now() < until {
            said = ask();
            if said.ends_with("ok") {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        stop.store(true, Ordering::SeqCst);
        assert!(loop_ended.join().is_ok(), "the panic ended the accept loop");
    });
    assert!(
        said.ends_with("ok"),
        "the slot of the panicked handler was kept: {said}"
    );
}

/// #1640: on stop every open connection is closed, so a handler blocked on its socket returns and the loop ends.
/// The handler's own read gives up after 4 s, so a regression fails the assertion instead of hanging.
#[test]
fn open_connections_are_closed_when_the_accept_loop_stops() {
    let dir = TestDir::new("stop");
    let path = dir.0.join("d.sock");
    let listener = UnixListener::bind(&path).unwrap();
    listener.set_nonblocking(true).unwrap();
    let (stop, serving) = (AtomicBool::new(false), AtomicBool::new(false));
    let mut closed = false;
    std::thread::scope(|scope| {
        let loop_ended = scope.spawn(|| {
            accept_loop(&listener, &stop, (own_uid(), 4), &|mut s, _| {
                s.set_read_timeout(Some(Duration::from_secs(4))).unwrap();
                serving.store(true, Ordering::SeqCst);
                let _ = s.read(&mut [0u8; 1]);
            });
        });
        let mut c = UnixStream::connect(&path).unwrap();
        let until = std::time::Instant::now() + Duration::from_secs(5);
        while !serving.load(Ordering::SeqCst) && std::time::Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
        stop.store(true, Ordering::SeqCst);
        c.set_read_timeout(Some(Duration::from_millis(1500)))
            .unwrap();
        closed = matches!(c.read(&mut [0u8; 1]), Ok(0));
        assert!(loop_ended.join().is_ok());
    });
    assert!(closed, "an open connection was left open at stop");
}

/// #2584: on macOS a socket whose peer has closed refuses every option. That is no failure, and what the peer wrote
/// before it closed is still there to be read, up to the end.
#[test]
fn a_peer_that_wrote_and_closed_is_still_read_to_the_end() {
    let (ours, mut theirs) = UnixStream::pair().unwrap();
    theirs.write_all(b"last words\n").unwrap();
    drop(theirs);
    unless_gone(ours.set_read_timeout(Some(RECHECK))).unwrap();
    unless_gone(ours.set_write_timeout(None)).unwrap();
    let mut all = String::new();
    rechecked(BufReader::new(ours))
        .read_to_string(&mut all)
        .unwrap();
    assert_eq!(all, "last words\n");
}

#[test]
fn a_socket_option_that_fails_for_another_reason_comes_through() {
    let bad = Err(io::Error::from_raw_os_error(libc::EBADF));
    assert_eq!(
        unless_gone(bad).unwrap_err().raw_os_error(),
        Some(libc::EBADF)
    );
    // the standard library's own refusal of a zero timeout is a mistake here, not a closed peer
    let (ours, _theirs) = UnixStream::pair().unwrap();
    assert!(unless_gone(ours.set_read_timeout(Some(Duration::ZERO))).is_err());
}

/// A private (0700) directory that goes when the test ends, even on a failed assertion. The tests here do not use
/// `bind`, which sets the process-wide umask for a moment and would race the tests that create directories.
struct TestDir(PathBuf);

impl TestDir {
    fn new(tag: &str) -> TestDir {
        use std::os::unix::fs::DirBuilderExt;
        let dir = PathBuf::from(format!("/tmp/kp{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        TestDir(dir)
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Whether `join gated` is admitted on the backend `unidentified_backend` gives a peer, with `probe` standing in for
/// the process-tree walk. The room requires a capability only a verified harness has.
fn joins_gated(probe: fn(u32) -> bool, evidence: &PeerEvidence) -> bool {
    use klatch::gateway::{AllowAll, Gateway, SystemClock};
    let dir = PathBuf::from(format!(
        "/tmp/kh{}-{:?}",
        std::process::id(),
        probe as usize
    ));
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("rooms.db");
    let gw = SharedGateway::spawn(move || {
        let store = klatch::store::SqliteStore::open(&path, &klatch::store::insecure_test_key())?;
        let g = Gateway::new(store, SystemClock, AllowAll);
        g.admin_set_room_require(
            &Principal::unattributed("admin"),
            "gated",
            Some("refuse:session-identity"),
        )?;
        Ok(g)
    })
    .unwrap();
    let shared = Shared {
        backend: gw.session_backend(),
        claude_code_at: probe,
        first_frame: Duration::from_secs(1),
        config: SessionConfig::default(),
    };
    let backend = unidentified_backend(&shared, evidence);
    let who = Principal::unattributed("unmapped-process");
    let script = "{\"v\":1,\"type\":\"request\",\"id\":\"j\",\"method\":\"join\",\"params\":{\"room\":\"gated\"}}\n";
    let mut out = Vec::new();
    Session::over(&backend, &who, &shared.config)
        .without_hello()
        .serve(Cursor::new(script.as_bytes().to_vec()), &mut out)
        .unwrap();
    drop((backend, shared, gw));
    let _ = std::fs::remove_dir_all(&dir);
    String::from_utf8(out).unwrap().contains("\"ok\":true")
}

/// #1096: only a peer whose pid the walk verifies as Claude Code gets the harness; every other peer is the floor.
#[test]
fn a_peer_in_a_verified_claude_code_session_joins_as_claude_code_and_any_other_as_the_floor() {
    let peer = PeerEvidence::Process { pid: 77, uid: 501 };
    assert!(joins_gated(|pid| pid == 77, &peer));
    assert!(!joins_gated(|_| false, &peer));
    // the probe is asked about the kernel's pid and about nothing else
    assert!(!joins_gated(
        |pid| pid == 77,
        &PeerEvidence::Process { pid: 78, uid: 501 }
    ));
    assert!(!joins_gated(
        |_| true,
        &PeerEvidence::DeclaredName("claude".into())
    ));
}

/// A fake credential, as the kernel would report it: this is the whole of the uid check, and a connection from
/// another uid cannot be made in a test.
#[test]
fn only_the_daemons_own_uid_is_accepted_and_the_pid_is_evidence_not_a_name() {
    let own = 501;
    let ev = local_evidence(
        PeerCred {
            pid: 4242,
            uid: 501,
        },
        own,
    )
    .unwrap();
    assert_eq!(
        ev,
        PeerEvidence::Process {
            pid: 4242,
            uid: 501
        }
    );
    for other in [0, 1, 500, 502, u32::MAX] {
        assert_eq!(
            local_evidence(
                PeerCred {
                    pid: 4242,
                    uid: other
                },
                own
            ),
            Err(WrongUid),
            "uid {other}"
        );
    }
    // root is another user too, when the daemon is not root
    assert_eq!(
        local_evidence(PeerCred { pid: 1, uid: 0 }, own),
        Err(WrongUid)
    );
    // whatever the pid, the principal is the same unmapped name: the pid never becomes a name
    for pid in [1, 4242, 0] {
        let ev = local_evidence(PeerCred { pid, uid: own }, own).unwrap();
        let p = unidentified(&ev);
        assert_eq!(p.member, "unmapped-process");
        assert_eq!(p.attribution, klatch::domain::Attribution::Unattributed);
    }
}

#[test]
fn a_directory_must_be_the_daemons_and_closed_to_group_and_others() {
    let d = Path::new("/tmp/x");
    assert!(directory_problem(d, 501, 0o40700, 501).is_none());
    assert!(directory_problem(d, 501, 0o40750, 501).is_none());
    assert!(directory_problem(d, 501, 0o40755, 501).is_none());
    for mode in [0o40777, 0o40770, 0o40707, 0o41777, 0o40722] {
        let p = directory_problem(d, 501, mode, 501).unwrap();
        assert!(
            p.contains("not safe") && p.contains("writable"),
            "{mode:o}: {p}"
        );
    }
    let p = directory_problem(d, 0, 0o40700, 501).unwrap();
    assert!(
        p.contains("not safe") && p.contains("owned by uid 0"),
        "{p}"
    );
}

#[test]
fn a_socket_path_longer_than_the_limit_is_refused_and_the_limit_is_named() {
    let limit = path_limit();
    assert!((90..=108).contains(&limit), "{limit}");
    let exact = "a".repeat(limit);
    assert!(path_problem(Path::new(&exact), limit).is_none());
    let long = "a".repeat(limit + 1);
    let p = path_problem(Path::new(&long), limit).unwrap();
    assert!(
        p.contains("too long") && p.contains(&format!("{limit} bytes")),
        "{p}"
    );
}

#[test]
fn the_first_line_is_capped_and_a_closed_peer_has_none() {
    let mut r = Cursor::new(b"abc\nrest".to_vec());
    assert_eq!(
        first_line(&mut r, 10, || Ok(())).unwrap().unwrap(),
        b"abc\n"
    );
    let mut r = Cursor::new(Vec::new());
    assert!(first_line(&mut r, 10, || Ok(())).unwrap().is_none());
    let mut r = Cursor::new(vec![b'x'; 100]);
    assert_eq!(
        first_line(&mut r, 10, || Ok(())).unwrap_err().kind(),
        io::ErrorKind::InvalidData
    );
    // exactly the cap, with its newline, is fine
    let mut line = vec![b'x'; 9];
    line.push(b'\n');
    let mut r = Cursor::new(line);
    assert!(first_line(&mut r, 10, || Ok(())).unwrap().is_some());
}

/// #2400: a peer that sends a byte just inside the per-read time is closed at the deadline for the whole frame.
#[test]
fn a_slow_drip_first_frame_is_closed_at_the_deadline_not_held_open() {
    let (mine, theirs) = UnixStream::pair().unwrap();
    let window = Duration::from_millis(400);
    let dripper = std::thread::spawn(move || {
        let mut theirs = theirs;
        // a byte every 150 ms: always inside a 400 ms per-read timeout, never a newline
        for _ in 0..16 {
            if theirs.write_all(b"x").is_err() {
                return;
            }
            std::thread::sleep(Duration::from_millis(150));
        }
    });
    let started = std::time::Instant::now();
    let mut reader = BufReader::new(mine);
    let err = first_line_within(&mut reader, window, 1024).unwrap_err();
    let took = started.elapsed();
    assert!(timed_out(&err), "{err}");
    assert!(
        took >= window && took < Duration::from_millis(900),
        "{took:?}"
    );
    drop(reader);
    dripper.join().unwrap();
}

/// A frame that completes inside the deadline is read whole, whatever the pieces.
#[test]
fn a_first_frame_that_arrives_in_pieces_inside_the_deadline_is_read() {
    let (mine, theirs) = UnixStream::pair().unwrap();
    let writer = std::thread::spawn(move || {
        let mut theirs = theirs;
        for part in [&b"ab"[..], b"cd", b"\n"] {
            theirs.write_all(part).unwrap();
            std::thread::sleep(Duration::from_millis(50));
        }
    });
    let mut reader = BufReader::new(mine);
    let line = first_line_within(&mut reader, Duration::from_secs(1), 1024).unwrap();
    assert_eq!(line.unwrap(), b"abcd\n");
    writer.join().unwrap();
}

#[test]
fn identify_is_recognised_only_as_a_well_formed_request() {
    assert!(matches!(
        classify(br#"{"v":1,"type":"request","id":"a","method":"identify","params":{"name":"x"}}"#),
        First::Identify { .. }
    ));
    for other in [
        &br#"{"v":1,"type":"request","id":"a","method":"post","params":{}}"#[..],
        br#"{"v":1,"type":"request","method":"identify"}"#,
        br#"{"v":1,"type":"ack","room":"r","seq":1}"#,
        b"garbage",
    ] {
        assert!(matches!(classify(other), First::Other));
    }
}

#[test]
fn options_need_a_socket_and_take_two_limits() {
    assert!(parse(&[]).is_err());
    assert!(parse(&["--socket"]).is_err());
    assert!(parse(&["--socket", "/tmp/a", "--bogus"]).is_err());
    assert!(parse(&["--socket", "/tmp/a", "--max-connections", "0"]).is_err());
    let o = parse(&[
        "--socket",
        "/tmp/a",
        "--max-connections",
        "3",
        "--first-frame-secs",
        "2",
    ])
    .unwrap();
    assert_eq!(o.max_connections, 3);
    assert_eq!(o.first_frame, Duration::from_secs(2));
}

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

use crate::shown_path_tests::{NASTY, Scratch, clean, err, nasty_in};

/// #1796: every refusal of `clear_path` names the socket escaped.
#[test]
fn clear_path_errors_are_escaped() {
    use std::os::unix::fs::PermissionsExt;
    let s = Scratch::new("clear");
    // cannot look at: the parent is a file
    let file = s.0.join("plain");
    std::fs::write(&file, b"x").unwrap();
    let blocked = Scratch::new("clear-blocked");
    let under_file = file.join(NASTY);
    clean(&err(clear_path(&under_file)));
    // exists and is not a socket
    let regular = nasty_in(&s.0);
    std::fs::write(&regular, b"x").unwrap();
    clean(&err(clear_path(&regular)));
    // a live daemon
    let live = nasty_in(&blocked.0);
    let _listener = UnixListener::bind(&live).unwrap();
    clean(&err(clear_path(&live)));
    // cannot tell whether it is in use: no permission to connect
    let denied_dir = Scratch::new("clear-denied");
    let denied = nasty_in(&denied_dir.0);
    let l = UnixListener::bind(&denied).unwrap();
    std::fs::set_permissions(&denied, std::fs::Permissions::from_mode(0o000)).unwrap();
    clean(&err(clear_path(&denied)));
    drop(l);
    // cannot remove the stale socket: the directory may not be changed
    let stale_dir = Scratch::new("clear-stale");
    let stale = nasty_in(&stale_dir.0);
    drop(UnixListener::bind(&stale).unwrap());
    std::fs::set_permissions(&stale_dir.0, std::fs::Permissions::from_mode(0o500)).unwrap();
    clean(&err(clear_path(&stale)));
}

/// #2399: an accept that fails for any reason but "nothing waiting" (descriptor limit, aborted connection) must pause
/// before the loop tries again, or the thread spins; an empty queue must not pause (the poll already waits).
#[test]
fn a_failed_accept_pauses_and_an_empty_queue_does_not() {
    use std::cell::Cell;
    let pauses = Cell::new(0u32);
    let pause = || pauses.set(pauses.get() + 1);
    let failing = || -> std::io::Result<UnixStream> { Err(std::io::Error::from_raw_os_error(24)) };
    assert!(next_connection_with(failing, pause).is_none());
    assert_eq!(pauses.get(), 1, "EMFILE must pause once");
    let empty = || -> std::io::Result<UnixStream> { Err(std::io::ErrorKind::WouldBlock.into()) };
    assert!(next_connection_with(empty, pause).is_none());
    assert_eq!(pauses.get(), 1, "WouldBlock must not pause");
    let (a, _b) = UnixStream::pair().unwrap();
    assert!(next_connection_with(|| Ok(a), pause).is_some());
    assert_eq!(pauses.get(), 1, "a connection must not pause");
}

/// #2676: the daemon refuses a `--max-connections` the (injected) soft limit cannot carry, and starts one it can.
#[test]
fn max_connections_beyond_the_descriptor_limit_is_refused() {
    let args = ["--socket", "/tmp/a", "--max-connections", "100"];
    let e = format!(
        "{:#}",
        parse_with_limit(&args, Some(256)).expect_err("refused")
    );
    assert!(
        e.contains("--max-connections 100") && e.contains("256"),
        "{e}"
    );
    assert_eq!(
        parse_with_limit(&args, Some(1024)).unwrap().max_connections,
        100
    );
}

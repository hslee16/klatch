//! A peer that sends requests and never reads its answers is not read from without limit (#2396): the daemon, run as a
//! child process against a throwaway store, stops taking the peer's bytes once its queues are full, so they wait in the
//! socket instead of in the daemon's memory.

use serde_json::json;
use std::io::{ErrorKind, Write};
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// A short directory under /tmp with a store home and a socket directory, and the daemon serving from it.
struct Daemon {
    dir: PathBuf,
    child: Child,
}

impl Daemon {
    fn started() -> Daemon {
        let dir = PathBuf::from(format!("/tmp/ki{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for sub in ["", "h", "s"] {
            std::fs::DirBuilder::new()
                .mode(0o700)
                .create(dir.join(sub))
                .unwrap();
        }
        let child = Command::new(env!("CARGO_BIN_EXE_klatch-server"))
            .arg("daemon")
            .arg("--socket")
            .arg(dir.join("s/d.sock"))
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", dir.join("h"))
            .env("KLATCH_HOME", dir.join("h"))
            .env("KLATCH_KEY_DIR", dir.join("h/keys"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("start klatch-server");
        Daemon { dir, child }
    }

    fn connect(&self) -> UnixStream {
        let until = Instant::now() + Duration::from_secs(60);
        loop {
            if let Ok(s) = UnixStream::connect(self.dir.join("s/d.sock")) {
                return s;
            }
            assert!(Instant::now() < until, "the daemon never listened");
            std::thread::sleep(Duration::from_millis(25));
        }
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn request(id: usize, pad: usize) -> Vec<u8> {
    let frame = json!({"v":1,"type":"request","id":id.to_string(),"method":"no_such_method",
        "params":{"pad":"x".repeat(pad)}});
    format!("{frame}\n").into_bytes()
}

#[test]
fn a_peer_that_never_reads_its_answers_cannot_make_the_daemon_take_requests_without_limit() {
    // far more than the socket buffers and the daemon's bounded queues can hold
    const ENOUGH: usize = 64 * 1024 * 1024;
    let daemon = Daemon::started();
    let mut peer = daemon.connect();
    // shorter than the daemon's stall limit (30 s), so the session is still open when a write times out
    peer.set_write_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    // many small requests fill the answer side, then large ones are what would pile up
    let small: Vec<u8> = (0..4_000).flat_map(|n| request(n, 0)).collect();
    let large = request(0, 1_000_000);
    let mut taken = 0;
    let mut chunk = &small;
    let stopped = loop {
        match peer.write_all(chunk) {
            Ok(()) => taken += chunk.len(),
            Err(e) => break Some(e.kind()),
        }
        if taken >= ENOUGH {
            break None;
        }
        chunk = &large;
    };
    assert!(
        matches!(stopped, Some(ErrorKind::WouldBlock | ErrorKind::TimedOut)),
        "the daemon took {taken} bytes from a peer that read nothing, then {stopped:?}"
    );
}

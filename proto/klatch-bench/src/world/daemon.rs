//! The world's own `klatch-server daemon` (#2853): a keyless worker holds no store key, so its commands go over a
//! Unix socket to a daemon that does. It serves this world's temporary store only, and is stopped with the world.

use super::World;
use crate::orphan_guard::Guarded;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

/// Enough connections for every worker of the largest scenario to be in a command at once.
const MAX_CONNECTIONS: &str = "128";

pub(super) struct Daemon {
    /// Holds the socket; short, because a socket path has few bytes and a world's directory may be long.
    dir: PathBuf,
    child: Child,
}

impl Daemon {
    pub(super) fn socket(&self) -> PathBuf {
        self.dir.join("d.sock")
    }

    /// A daemon on the store in `home`, returned once it listens.
    fn start(bin: &Path, home: &Path, key_dir: &Path) -> Result<Daemon, String> {
        use std::os::unix::fs::DirBuilderExt;
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = PathBuf::from(format!(
            "/tmp/kb{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(&dir)
            .map_err(|e| format!("socket directory {}: {e}", dir.display()))?;
        let log = home.join("daemon.log");
        let err = std::fs::File::create(&log).map_err(|e| e.to_string())?;
        let child = Command::new(bin)
            .args(["daemon", "--max-connections", MAX_CONNECTIONS, "--socket"])
            .arg(dir.join("d.sock"))
            .env_clear()
            .env("HOME", home)
            .env("KLATCH_HOME", home)
            .env("KLATCH_KEY_DIR", key_dir)
            // read at every call, so the daemon sees the world's clock move; absent, it has the real time
            .env("KLATCH_NOW_FILE", home.join("klatch-now"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::from(err))
            .spawn()
            .guarded()
            .map_err(|e| format!("start klatch-server daemon: {e}"))?;
        let daemon = Daemon { dir, child };
        let until = Instant::now() + Duration::from_secs(30);
        let said = || std::fs::read_to_string(&log).unwrap_or_default();
        while !said().contains("daemon listening on") {
            if Instant::now() >= until {
                return Err(format!("the daemon never listened: {}", said().trim()));
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        Ok(daemon)
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl World {
    /// Start this world's daemon, if it has none yet. Every worker command from then on has `KLATCH_SOCKET`.
    pub fn start_daemon(&self) -> Result<(), String> {
        if self.daemon.borrow().is_none() {
            let bin = crate::find_daemon_binary()?;
            self.count_call();
            let daemon = Daemon::start(&bin, &self.home, &self.key_dir())?;
            *self.daemon.borrow_mut() = Some(daemon);
        }
        Ok(())
    }

    pub(super) fn socket(&self) -> Option<PathBuf> {
        self.daemon.borrow().as_ref().map(Daemon::socket)
    }

    #[cfg(test)]
    pub(super) fn daemon_pid(&self) -> Option<u32> {
        self.daemon.borrow().as_ref().map(|d| d.child.id())
    }
}

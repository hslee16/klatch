//! A world: one temporary klatch store and the real binary, driven as named members.
//!
//! The pieces live by area: `integrity` examines the store at the end of a scenario, `terminal` drives the commands
//! that ask for the admin passphrase at a pseudo-terminal, `wire` speaks the `serve --stdio` protocol, `read_all`
//! drains a room page by page, `worker` runs commands as credentialed workers, and `codex` runs klatch as a Codex
//! session would.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

mod codex;
mod daemon;
mod integrity;
mod read_all;
mod terminal;
mod wire;
mod worker;

pub use codex::CodexInput;
pub use worker::WorkerLauncher;

#[cfg(test)]
mod read_all_and_pipe_tests;
#[cfg(test)]
mod tests;

pub struct World {
    pub bin: PathBuf,
    /// Declared before `_dir`, so the daemon is stopped before its store is removed.
    daemon: std::cell::RefCell<Option<daemon::Daemon>>,
    /// The store directory every command of this world uses (`KLATCH_HOME`).
    pub home: PathBuf,
    /// Holds the directory: removed with the world, also on a panic, and capped in size (#995).
    _dir: crate::test_dir::TestDir,
    calls: Cell<u64>,
    clock: Cell<Option<i64>>,
    damaged: Cell<bool>,
}

/// What one klatch command did.
pub struct Run {
    pub ok: bool,
    pub stdout: String,
    pub stderr: String,
}

impl Run {
    /// The result of a finished process: its exit status and both outputs as text.
    fn of_output(o: &Output) -> Run {
        Run {
            ok: o.status.success(),
            stdout: String::from_utf8_lossy(&o.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&o.stderr).into_owned(),
        }
    }

    /// A command that never ran: nothing on standard output, `stderr` saying why.
    fn failed(stderr: String) -> Run {
        Run {
            ok: false,
            stdout: String::new(),
            stderr,
        }
    }

    /// The result of `output()` on the command for `bin`: what the process did, or that it could not start.
    fn of_started(out: std::io::Result<Output>, bin: &Path) -> Run {
        match out {
            Ok(o) => Run::of_output(&o),
            Err(e) => Run::failed(format!("could not start {}: {e}", bin.display())),
        }
    }
}

impl World {
    pub fn new(bin: &Path) -> World {
        let dir = crate::test_dir::TestDir::new("bench");
        let home = dir.to_path_buf();
        World {
            _dir: dir,
            bin: bin.to_path_buf(),
            daemon: Default::default(),
            home,
            calls: Cell::new(0),
            clock: Cell::new(None),
            damaged: Cell::new(false),
        }
    }

    /// Whether the scenario made a store (an empty file is a database that was never written).
    pub fn has_store(&self) -> bool {
        std::fs::metadata(self.home.join("rooms.db")).is_ok_and(|m| m.len() > 0)
    }

    /// A scenario that breaks the store or an archive on purpose says so (and why), so the end-of-scenario check does
    /// not fail it for the damage it made. Each use is a place where the check does not run.
    pub fn expect_damage(&self, _why: &str) {
        self.damaged.set(true);
    }

    /// Fix klatch's clock for every later command of this world (unix seconds); needs the test-clock binary.
    pub fn set_clock(&self, t: i64) {
        self.clock.set(Some(t));
        // a running process reads this file at every call, so it sees the clock move (#1051)
        let _ = std::fs::write(self.home.join("klatch-now"), t.to_string());
    }

    /// Move klatch's clock forward (or back, with a negative number) from where it is.
    pub fn advance(&self, secs: i64) {
        self.set_clock(self.clock.get().unwrap_or(0) + secs);
    }

    /// How many klatch processes this world has started.
    pub fn calls(&self) -> u64 {
        self.calls.get()
    }

    /// Count one more process started by this world.
    fn count_call(&self) {
        self.calls.set(self.calls.get() + 1);
    }

    /// The directory of this world's keys (`KLATCH_KEY_DIR`).
    fn key_dir(&self) -> PathBuf {
        self.home.join("keys")
    }

    fn command(&self, who: &str, args: &[&str]) -> Command {
        self.count_call();
        let mut c = Command::new(&self.bin);
        c.env_clear()
            .env("KLATCH_HOME", &self.home)
            .env("KLATCH_KEY_DIR", self.key_dir())
            .env("KLATCH_NAME", who)
            .args(args)
            .stdin(Stdio::null());
        if let Some(t) = self.clock.get() {
            c.env("KLATCH_NOW", t.to_string())
                .env("KLATCH_NOW_FILE", self.home.join("klatch-now"));
        }
        c
    }

    /// Run `klatch <args>` as member `who`.
    pub fn run(&self, who: &str, args: &[&str]) -> Run {
        // the launcher's commands ask for the admin passphrase at a terminal (#1233)
        if is_launcher_command(who, args) {
            return self.launcher(args);
        }
        Run::of_started(self.command(who, args).output(), &self.bin)
    }

    /// Run `klatch <args>` as member `who` with more environment variables, for a command that takes its consent that
    /// way (`KLATCH_MIGRATE_PLAINTEXT`, #2245).
    pub fn run_env(&self, who: &str, args: &[&str], vars: &[(&str, &str)]) -> Run {
        let mut c = self.command(who, args);
        c.envs(vars.iter().copied());
        Run::of_started(c.output(), &self.bin)
    }

    /// Run a command that must succeed; its output, or an error naming the command and what it said.
    pub fn ok(&self, who: &str, args: &[&str]) -> Result<String, String> {
        let r = self.run(who, args);
        if r.ok {
            Ok(r.stdout)
        } else {
            Err(format!(
                "{who}: klatch {args:?} failed: {}",
                r.stderr.trim()
            ))
        }
    }

    /// Run a command that must be refused; what it said on standard error.
    pub fn refused(&self, who: &str, args: &[&str]) -> Result<String, String> {
        let r = self.run(who, args);
        if r.ok {
            Err(format!(
                "{who}: klatch {args:?} succeeded but should have been refused: {}",
                r.stdout.trim()
            ))
        } else {
            Ok(r.stderr)
        }
    }

    /// Start a klatch process with a piped standard input, for scenarios that feed it by hand or kill it.
    pub fn spawn_piped(&self, who: &str, args: &[&str]) -> std::io::Result<std::process::Child> {
        self.command(who, args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
    }

    /// Start `klatch-server channel` as `who` (scope `bot:channel`) with piped standard input and output, on this
    /// world's store (#1078). The environment is cleared, `HOME` is the world's directory.
    pub fn spawn_channel(&self, who: &str) -> Result<std::process::Child, String> {
        let bin = crate::find_server_binary()?;
        self.count_call();
        Command::new(bin)
            .arg("channel")
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", &self.home)
            .env("KLATCH_HOME", &self.home)
            .env("KLATCH_KEY_DIR", self.key_dir())
            .env("KLATCH_NAME", who)
            .env("KLATCH_SCOPE", "bot:channel")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("start klatch-server: {e}"))
    }

    /// Start a klatch process and return it, for concurrent scenarios.
    pub fn spawn(&self, who: &str, args: &[&str]) -> std::io::Result<std::process::Child> {
        self.command(who, args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
    }
}

/// Whether `run` hands the command to `launcher`: one of the launcher's own commands, which ask for the admin
/// passphrase at a terminal.
fn is_launcher_command(who: &str, args: &[&str]) -> bool {
    who == "launcher" && matches!(args.first(), Some(&("worker" | "anchor" | "run" | "judge")))
}

#[cfg(test)]
mod run_tests {
    use super::*;

    #[test]
    fn only_the_launchers_own_commands_go_to_the_terminal() {
        for first in ["worker", "anchor", "run", "judge"] {
            assert!(is_launcher_command("launcher", &[first, "x"]), "{first}");
        }
        assert!(!is_launcher_command("launcher", &["read", "lobby"]));
        assert!(!is_launcher_command("launcher", &[]));
        assert!(!is_launcher_command("alice", &["worker", "list"]));
    }

    #[test]
    fn a_command_that_cannot_start_is_a_failed_run_naming_the_binary() {
        let w = World::new(Path::new("/nonexistent/klatch-bench-probe"));
        let r = w.run("alice", &["read", "lobby"]);
        assert!(!r.ok);
        assert_eq!(r.stdout, "");
        assert!(
            r.stderr
                .starts_with("could not start /nonexistent/klatch-bench-probe: "),
            "{}",
            r.stderr
        );
        assert_eq!(w.calls(), 1);
    }

    #[test]
    fn the_clock_moves_from_where_it_is_and_is_written_for_running_processes() {
        let w = World::new(Path::new("unused"));
        w.advance(5);
        w.advance(-2);
        let file = std::fs::read_to_string(w.home.join("klatch-now")).unwrap();
        assert_eq!(file, "3");
    }
}

//! Credentialed workers: issuing a credential inside the world's own temporary store, and running commands as the
//! worker that holds its key bundle (from the world, or from threads through a `WorkerLauncher`).

use super::{Run, World};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Runs commands as credentialed workers; cheap to clone and safe to share between threads.
#[derive(Clone)]
pub struct WorkerLauncher {
    bin: PathBuf,
    home: PathBuf,
    now: Option<i64>,
    /// The world's daemon, when it runs one: where a keyless worker's commands go.
    socket: Option<PathBuf>,
}

impl WorkerLauncher {
    /// Run `klatch <args>` as the worker whose key bundle is at `bundle`.
    pub fn run(&self, bundle: &Path, args: &[&str]) -> Run {
        let mut c = Command::new(&self.bin);
        c.env_clear()
            .env("KLATCH_HOME", &self.home)
            .env("KLATCH_IDENTITY_FILE", bundle)
            .args(args)
            .stdin(Stdio::null());
        if let Some(t) = self.now {
            c.env("KLATCH_NOW", t.to_string());
        }
        if let Some(s) = &self.socket {
            c.env("KLATCH_SOCKET", s);
        }
        Run::of_started(c.output(), &self.bin)
    }
}

/// What `klatch worker issue` is told: the member, its clearance, its lifetime, and where to write the bundle.
struct IssueRequest<'a> {
    member: &'a str,
    clearance: &'a str,
    ttl: String,
    max_life: Option<String>,
    out: String,
}

impl IssueRequest<'_> {
    /// The `klatch` arguments of the request, issued with `lead` as the parent.
    fn argv(&self) -> Vec<&str> {
        let mut args = vec![
            "worker",
            "issue",
            self.member,
            "--clearance",
            self.clearance,
            "--ttl",
            &self.ttl,
            "--parent",
            "lead",
            "--out",
            &self.out,
        ];
        if let Some(c) = &self.max_life {
            args.extend(["--max-life", c]);
        }
        args
    }
}

impl World {
    /// A launcher for running many workers at once from threads: it holds only what a command needs, so unlike the
    /// world it can be shared.
    pub fn worker_launcher(&self) -> WorkerLauncher {
        WorkerLauncher {
            bin: self.bin.clone(),
            home: self.home.clone(),
            now: self.clock.get(),
            socket: self.socket(),
        }
    }

    /// The command for `klatch <args>` as the worker holding `bundle`: no name and no key directory, only the path of
    /// the bundle, as a launcher would hand it.
    fn worker_command(&self, bundle: &Path, args: &[&str]) -> Command {
        let mut c = self.command("unused", args);
        c.env_remove("KLATCH_NAME")
            .env_remove("KLATCH_KEY_DIR")
            .env("KLATCH_IDENTITY_FILE", bundle);
        if let Some(s) = self.socket() {
            c.env("KLATCH_SOCKET", s);
        }
        c
    }

    /// Run `klatch <args>` as a worker holding the key bundle at `bundle`: no name and no key directory, only the
    /// path of the bundle, as a launcher would hand it.
    pub fn as_worker(&self, bundle: &Path, args: &[&str]) -> Run {
        Run::of_started(self.worker_command(bundle, args).output(), &self.bin)
    }

    /// Issue a credential for `member` inside this world's own temporary store, as a launcher would (`klatch worker
    /// issue`), and return the path of the key bundle it wrote under the world's home. `life` is the idle timeout and
    /// the optional most seconds from issue. The credential exists only in this world: its store, its key directory
    /// and its bundle are all temporary, and nothing of the live keychain or `~/.klatch` is read or written. Run
    /// commands as the worker with `as_worker`.
    pub fn issue_worker(
        &self,
        member: &str,
        clearance: &str,
        life: (i64, Option<i64>),
    ) -> Result<PathBuf, String> {
        self.issue(member, clearance, life, false)
    }

    /// As `issue_worker`, but the bundle holds no store key (#2853): the world's daemon is started, and the worker's
    /// commands reach the store through it.
    pub fn issue_keyless_worker(
        &self,
        member: &str,
        clearance: &str,
        life: (i64, Option<i64>),
    ) -> Result<PathBuf, String> {
        let bundle = self.issue(member, clearance, life, true)?;
        self.start_daemon()?;
        Ok(bundle)
    }

    fn issue(
        &self,
        member: &str,
        clearance: &str,
        life: (i64, Option<i64>),
        keyless: bool,
    ) -> Result<PathBuf, String> {
        let out = self.home.join(format!("{member}.bundle"));
        let (ttl, max_life) = life;
        let request = IssueRequest {
            member,
            clearance,
            ttl: ttl.to_string(),
            max_life: max_life.map(|m| m.to_string()),
            out: out.to_string_lossy().into_owned(),
        };
        let mut args = request.argv();
        if keyless {
            args.push("--keyless");
        }
        // a launcher command asks for the admin passphrase at a terminal (#1233)
        self.set_passphrase();
        let (ok, text) = crate::pty::run_on_pty(
            self.command("launcher", &args),
            vec![crate::pty::PASS.to_string()],
        );
        if !ok {
            return Err(format!("klatch {} failed: {}", args.join(" "), text.trim()));
        }
        Ok(out)
    }

    /// Start `klatch <args>` as the worker holding `bundle`, with piped standard input and output, for a process that
    /// proves its credential once at the start and stays up (`serve --stdio`) while the scenario ends the credential.
    pub fn spawn_worker_piped(
        &self,
        bundle: &Path,
        args: &[&str],
    ) -> std::io::Result<std::process::Child> {
        self.worker_command(bundle, args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(max_life: Option<&str>) -> IssueRequest<'static> {
        IssueRequest {
            member: "w-1",
            clearance: "internal",
            ttl: "600".into(),
            max_life: max_life.map(String::from),
            out: "/x/w-1.bundle".into(),
        }
    }

    #[test]
    fn an_issue_request_names_the_member_clearance_ttl_parent_and_bundle() {
        assert_eq!(
            request(None).argv(),
            [
                "worker",
                "issue",
                "w-1",
                "--clearance",
                "internal",
                "--ttl",
                "600",
                "--parent",
                "lead",
                "--out",
                "/x/w-1.bundle"
            ]
        );
    }

    #[test]
    fn a_worker_launcher_carries_the_world_clock() {
        let w = World::new(Path::new("unused"));
        assert_eq!(w.worker_launcher().now, None);
        w.set_clock(42);
        assert_eq!(w.worker_launcher().now, Some(42));
    }

    #[test]
    fn a_most_life_comes_last_when_there_is_one() {
        let req = request(Some("900"));
        let argv = req.argv();
        assert_eq!(argv[argv.len() - 2..], ["--max-life", "900"]);
        assert_eq!(argv.len(), 13);
    }
}

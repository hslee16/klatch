//! Commands run at a pseudo-terminal, where the admin passphrase (#1233) and any confirmation are typed when asked:
//! admin commands, launcher commands, and the judge with a fake `claude`.

use super::{Run, World};
use crate::pty::{PASS, TtyChild, run_on_pty, without_prompts};
use std::path::{Path, PathBuf};

impl Run {
    /// The result of a command run at a pseudo-terminal: the prompts the terminal echoed are taken out of stdout.
    pub(super) fn from_terminal(ok: bool, text: &str, stderr: String) -> Run {
        Run {
            ok,
            stdout: without_prompts(text),
            stderr,
        }
    }
}

/// The `klatch` arguments of an admin command: `admin` and then `args`.
fn admin_argv<'a>(args: &[&'a str]) -> Vec<&'a str> {
    let mut full = vec!["admin"];
    full.extend_from_slice(args);
    full
}

/// The lines typed at the terminal: the admin passphrase, then `rest`.
fn passphrase_then(rest: &str) -> Vec<String> {
    vec![PASS.to_string(), rest.to_string()]
}

/// The `klatch` arguments of one round of the hosted judge with spending capped at `ceiling`.
fn hosted_judge_argv(ceiling: &str) -> [&str; 7] {
    [
        "judge",
        "run",
        "--once",
        "--hosted-judge",
        "sonnet",
        "--hosted-ceiling",
        ceiling,
    ]
}

/// The shell script that stands in for `claude`: it swallows its input and prints `reply`.
fn fake_claude_script(reply: &str) -> String {
    format!("#!/bin/sh\ncat >/dev/null\ncat <<'REPLY'\n{reply}\nREPLY\n")
}

/// Write the fake `claude` into `dir` as an executable script that prints `reply`.
fn write_fake_claude(dir: &Path, reply: &str) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let script = dir.join("claude");
    std::fs::create_dir_all(dir)
        .and_then(|_| std::fs::write(&script, fake_claude_script(reply)))
        .and_then(|_| std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)))
}

impl World {
    /// Set the admin passphrase of this world's store once (typed twice at a pseudo-terminal), as a person does after
    /// installing (#1233). Every admin and launcher command asks for it.
    pub fn set_passphrase(&self) {
        let marker = self.home.join("passphrase-was-set");
        if marker.exists() {
            return;
        }
        let c = self.command("admin", &["admin", "init-passphrase"]);
        let (ok, text) = run_on_pty(c, vec![PASS.to_string(), PASS.to_string()]);
        if ok {
            let _ = std::fs::write(marker, "");
        } else {
            eprintln!("could not set the bench passphrase: {text}");
        }
    }

    /// Run `klatch admin <args>` the way a person would at a terminal: a pseudo-terminal where the admin passphrase
    /// is typed when asked, then `typed` for a confirmation. The output is what the terminal showed.
    pub fn admin(&self, args: &[&str], typed: &str) -> Run {
        self.set_passphrase();
        let c = self.command("admin", &admin_argv(args));
        let (ok, text) = run_on_pty(c, passphrase_then(typed));
        Run::from_terminal(ok, &text, String::new())
    }

    /// Run `klatch admin <args>` at a pseudo-terminal for a command that runs before the store opens (`recover` with
    /// the key lost): the store cannot be read, so there is no admin passphrase to ask for, and only the typed
    /// confirmation is answered.
    pub fn admin_keyless(&self, args: &[&str], typed: &str) -> Run {
        let c = self.command("admin", &admin_argv(args));
        let (ok, text) = run_on_pty(c, vec![typed.to_string()]);
        Run::from_terminal(ok, &text, text.clone())
    }

    /// As `admin_keyless`, for a command that asks for more than one line (`recover` asks for the recovery code, which
    /// is never an argument, #2246, and then the confirmation): `lines` are typed one per prompt.
    pub fn admin_keyless_typing(&self, args: &[&str], lines: &[&str]) -> Run {
        let c = self.command("admin", &admin_argv(args));
        let (ok, text) = run_on_pty(c, lines.iter().map(|l| l.to_string()).collect());
        Run::from_terminal(ok, &text, text.clone())
    }

    /// As `admin`, with `lines` typed after the passphrase, one per prompt (`recover --label` asks for the
    /// confirmation and then the recovery code).
    pub fn admin_typing(&self, args: &[&str], lines: &[&str]) -> Run {
        self.set_passphrase();
        let c = self.command("admin", &admin_argv(args));
        let mut typed = vec![PASS.to_string()];
        typed.extend(lines.iter().map(|l| l.to_string()));
        let (ok, text) = run_on_pty(c, typed);
        Run::from_terminal(ok, &text, String::new())
    }

    /// Start `klatch admin <args>` at a pseudo-terminal without waiting, for scenarios that run several at once. The
    /// passphrase and the confirmation line are typed when it asks.
    pub fn spawn_admin(&self, args: &[&str]) -> std::io::Result<TtyChild> {
        self.set_passphrase();
        TtyChild::start(
            self.command("admin", &admin_argv(args)),
            passphrase_then(""),
        )
    }

    /// Run a launcher command (`run`, `worker`, `anchor`, `judge`) at a pseudo-terminal where the admin passphrase is
    /// typed when asked (#1233). The output is what the terminal showed.
    pub fn launcher(&self, args: &[&str]) -> Run {
        self.set_passphrase();
        let (ok, text) = run_on_pty(self.command("launcher", args), vec![PASS.to_string()]);
        Run::from_terminal(ok, &text, String::new())
    }

    /// Run `klatch judge run --once` as the launcher with the opt-in hosted judge on (`--hosted-judge sonnet
    /// --hosted-ceiling <ceiling>`), where the `claude` binary is a local script that prints `reply` (the JSON of
    /// `claude -p --output-format json`) and never reaches a model or the network (#1051). `PATH` holds only the
    /// script's directory and the system's, so no real `claude` is ever found.
    pub fn judge_with_fake_claude(&self, ceiling: &str, reply: &str) -> Run {
        let dir: PathBuf = self.home.join("fakebin");
        if let Err(e) = write_fake_claude(&dir, reply) {
            return Run::failed(format!("could not make the fake claude: {e}"));
        }
        let mut c = self.command("launcher", &hosted_judge_argv(ceiling));
        c.env("PATH", format!("{}:/usr/bin:/bin", dir.display()))
            .env("HOME", &self.home);
        // the judge asks for the admin passphrase at a terminal (#1233)
        self.set_passphrase();
        let (ok, text) = run_on_pty(c, vec![PASS.to_string()]);
        Run::from_terminal(ok, &text, String::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_admin_command_is_admin_then_its_arguments() {
        assert_eq!(
            admin_argv(&["audit", "--json"]),
            ["admin", "audit", "--json"]
        );
    }

    #[test]
    fn the_passphrase_is_typed_before_the_confirmation() {
        assert_eq!(passphrase_then("rotate"), [PASS, "rotate"]);
    }

    #[test]
    fn the_hosted_judge_runs_once_with_sonnet_and_the_ceiling() {
        assert_eq!(
            hosted_judge_argv("secret"),
            [
                "judge",
                "run",
                "--once",
                "--hosted-judge",
                "sonnet",
                "--hosted-ceiling",
                "secret"
            ]
        );
    }

    #[test]
    fn the_fake_claude_swallows_its_input_and_prints_the_reply() {
        assert_eq!(
            fake_claude_script("{}"),
            "#!/bin/sh\ncat >/dev/null\ncat <<'REPLY'\n{}\nREPLY\n"
        );
    }
}

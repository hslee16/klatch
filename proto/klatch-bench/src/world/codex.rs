//! Running klatch as a Codex session would (#341): no typed name, no registry, input from the hook or the thread id.

use super::{Run, World};
use std::process::{Command, Output, Stdio};

/// What a Codex process hands klatch: a hook's JSON on standard input, or the thread id of a command it runs.
pub enum CodexInput<'a> {
    Hook(&'a str),
    Thread(&'a str),
}

impl<'a> CodexInput<'a> {
    /// What goes on standard input, and the thread id for `CODEX_THREAD_ID` when there is one.
    fn payload_and_thread(&self) -> (&'a str, Option<&'a str>) {
        match *self {
            CodexInput::Hook(json) => (json, None),
            CodexInput::Thread(id) => ("", Some(id)),
        }
    }
}

/// Start `c`, write `payload` to its standard input, and wait for it.
fn run_with_input(mut c: Command, payload: &str) -> std::io::Result<Output> {
    use std::io::Write;
    c.spawn().and_then(|mut child| {
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(payload.as_bytes())?;
        }
        child.wait_with_output()
    })
}

impl World {
    /// The command for `klatch --codex <args>`: a cleared environment whose `HOME` and working directory are the
    /// world's, every stream piped.
    fn codex_command(&self, args: &[&str]) -> Command {
        self.count_call();
        let mut c = Command::new(&self.bin);
        c.env_remove("KLATCH_IDENTITY_FILE");
        c.env_clear()
            .env("KLATCH_HOME", &self.home)
            .env("KLATCH_KEY_DIR", self.key_dir())
            .env("HOME", &self.home)
            .current_dir(&self.home)
            .arg("--codex")
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        c
    }

    /// Run `klatch --codex <args>` as a Codex session would: no typed name, no registry (the home holds none), the
    /// hook's JSON on standard input, or the thread id as `CODEX_THREAD_ID` for a command (#341).
    pub fn codex(&self, args: &[&str], input: CodexInput) -> Run {
        let (payload, thread) = input.payload_and_thread();
        let mut c = self.codex_command(args);
        if let Some(t) = thread {
            c.env("CODEX_THREAD_ID", t);
        }
        match run_with_input(c, payload) {
            Ok(o) => Run::of_output(&o),
            Err(e) => Run::failed(format!("could not run {}: {e}", self.bin.display())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hook_is_its_json_on_standard_input_and_no_thread() {
        assert_eq!(CodexInput::Hook("{}").payload_and_thread(), ("{}", None));
    }

    #[test]
    fn a_thread_is_its_id_and_nothing_on_standard_input() {
        assert_eq!(
            CodexInput::Thread("t-1").payload_and_thread(),
            ("", Some("t-1"))
        );
    }
}

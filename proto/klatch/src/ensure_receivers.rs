//! `klatch ensure-receivers run` (#1341): what the SessionStart and Stop hooks that `klatch init --ensure-receivers`
//! installs execute. It runs ONE configured command (an argv list, never a shell string) that starts local receivers
//! (for example `proto/scripts/gh-watch ensure`), with a bounded timeout, and prints exactly one fixed status line.
//!
//! What it never does: start a forwarder (any command or argument naming one is refused, because the forwarder needs
//! the human's `admin:repo_hook` token), run a command that is not inside the repository or the directory the klatch
//! binary lives in (checked again at every run, after resolving links), show anything the command printed (its output
//! is discarded: it is data a hook must not relay), open a socket or read a credential, or fail the session (it exits 0
//! whatever happened, and says what happened in the one line).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// The longest the command may run before it is killed: under the 30 s timeout the hook entry carries, so the line is
/// printed before Claude Code gives up on the hook.
pub const RUN_SECS: u64 = 25;

/// The events the hook is installed on.
pub const EVENTS: [&str; 2] = ["SessionStart", "Stop"];

/// The text a status line starts with.
const PREFIX: &str = "klatch: ensure-receivers:";

fn plain_word(w: &str) -> bool {
    !w.is_empty()
        && w.chars()
            .all(|c| c.is_ascii_alphanumeric() || "/_.-+:@%,=~".contains(c))
}

/// The nearest directory at or above `dir` with a `.git`, else `dir` itself.
pub fn repo_root(dir: &Path) -> PathBuf {
    dir.ancestors()
        .take(64)
        .find(|d| d.join(".git").exists())
        .unwrap_or(dir)
        .to_path_buf()
}

/// Whether a word names a forwarder (the one thing this hook must never start).
fn names_forwarder(w: &str) -> bool {
    w.to_ascii_lowercase().contains("forward")
}

/// An argument of the configured command: plain characters only (so the hook command needs no quoting and no shell
/// ever sees anything but words), and never a word that names the forwarder.
pub fn check_arg(arg: &str) -> Result<(), String> {
    if !plain_word(arg) {
        return Err(format!(
            "the argument {} has a character a hook command cannot carry safely (use letters, digits and / _ . - + : @ % , = ~ only)",
            klatch::domain::shown(arg)
        ));
    }
    if names_forwarder(arg) {
        return Err(format!(
            "the argument {} names the forwarder; the forwarder needs the human's token and is never started by a hook",
            klatch::domain::shown(arg)
        ));
    }
    Ok(())
}

/// The command as it will be stored and run: absolute, plain characters, a regular file whose resolved path is inside
/// `repo` or `exe_dir` (so a link that leaves them is refused), and not a forwarder. Returns the resolved path.
pub fn resolve(path: &str, repo: &Path, exe_dir: Option<&Path>) -> Result<PathBuf, String> {
    if !path.starts_with('/') {
        return Err(format!(
            "the command path must be absolute: {}",
            klatch::domain::shown(path)
        ));
    }
    if !plain_word(path) {
        return Err(format!(
            "the command path has a character a hook command cannot carry safely (use letters, digits and / _ . - + : @ % , = ~ only): {}",
            klatch::domain::shown(path)
        ));
    }
    let real = std::fs::canonicalize(path).map_err(|_| {
        format!(
            "the command does not exist (or cannot be read): {}",
            klatch::domain::shown(path)
        )
    })?;
    if !real.is_file() {
        return Err(format!(
            "the command is not a regular file: {}",
            klatch::domain::shown(path)
        ));
    }
    let name = real.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let given = Path::new(path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("");
    // the file names only, never a directory component (#2390)
    if names_forwarder(name) || names_forwarder(given) {
        return Err(format!(
            "the command {} names the forwarder; the forwarder needs the human's token and is never started by a hook",
            klatch::domain::shown(path)
        ));
    }
    let roots = [Some(repo), exe_dir]
        .into_iter()
        .flatten()
        .filter_map(|r| std::fs::canonicalize(r).ok());
    if !roots.into_iter().any(|r| real.starts_with(&r)) {
        return Err(format!(
            "the command is not inside this repository or the klatch install directory (after resolving links): {}",
            klatch::domain::shown(path)
        ));
    }
    Ok(real)
}

/// The directory the running klatch binary is in, resolved.
pub fn exe_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    std::fs::canonicalize(exe.parent()?).ok()
}

/// Run the hook: validate `event` and `argv` (command, then its arguments), run the command with output discarded, and
/// return the one status line. Never fails; a refusal or a failure is the line.
pub fn run(event: &str, argv: &[String], timeout_secs: u64, cwd: &Path) -> String {
    let line = |what: String| format!("{PREFIX} {what}");
    if !EVENTS.contains(&event) {
        return line(format!(
            "refused: unknown event {}",
            klatch::domain::shown(event)
        ));
    }
    let Some((cmd, args)) = argv.split_first() else {
        return line("refused: no command configured".to_string());
    };
    if let Some(e) = args.iter().find_map(|a| check_arg(a).err()) {
        return line(format!("refused: {e}"));
    }
    let real = match resolve(cmd, &repo_root(cwd), exe_dir().as_deref()) {
        Ok(real) => real,
        Err(e) => return line(format!("refused: {e}")),
    };
    let secs = timeout_secs.clamp(1, RUN_SECS);
    let mut child = match Command::new(&real)
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(child) => child,
        Err(_) => return line("could not start the command".to_string()),
    };
    let deadline = Instant::now() + Duration::from_secs(secs);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                return match status.code() {
                    Some(0) => line("ok".to_string()),
                    Some(n) => line(format!("failed (exit {n})")),
                    None => line("failed (killed by a signal)".to_string()),
                };
            }
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return line(format!("timed out after {secs}s"));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(25)),
            Err(_) => return line("failed (could not wait for the command)".to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_argument_must_be_plain_and_never_name_the_forwarder() {
        assert!(check_arg("ensure").is_ok());
        assert!(check_arg("--receiver=local").is_ok());
        assert!(check_arg("a b").is_err());
        assert!(check_arg("$HOME").is_err());
        assert!(check_arg("").is_err());
        assert!(check_arg("Forwarder").unwrap_err().contains("forwarder"));
    }

    #[test]
    fn the_status_line_is_one_line_for_a_hostile_event() {
        let line = run("a\nb\u{1b}[31m", &["/x".into()], 1, Path::new("/"));
        assert_eq!(line.lines().count(), 1, "{line:?}");
        assert!(!line.contains('\u{1b}'));
    }
}

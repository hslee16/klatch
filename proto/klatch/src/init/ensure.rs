//! The ensure-receivers hook (#1341): a SessionStart and a Stop entry of their own that run
//! `klatch ensure-receivers run --event EVENT -- COMMAND ARGS...`, which runs the configured command for local receivers
//! with a bounded timeout and prints one status line. Opt in with `--ensure-receivers PATH`; it never starts the
//! forwarder, and the entries are told apart from every other hook by the ` ensure-receivers run --event ` words.

use super::*;
use crate::ensure_receivers::{self, EVENTS};

/// The marker words of klatch's ensure-receivers command.
const MARK: &str = " ensure-receivers run --event ";

/// What to do with the ensure-receivers hook.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ensure {
    /// Leave the entries as they are.
    Keep,
    /// Remove them.
    Off,
    /// Install or update them: the command (an absolute path) and its arguments.
    On { path: String, args: Vec<String> },
}

impl Ensure {
    /// The state two flags set: the command to run (with its arguments), or the removal flag; neither keeps things.
    pub fn from_flags(path: Option<String>, args: Vec<String>, off: bool) -> Self {
        match (path, off) {
            (Some(path), _) => Self::On { path, args },
            (None, true) => Self::Off,
            (None, false) => Self::Keep,
        }
    }

    /// The same, with the command checked and resolved (a link followed) against the repository of `project_dir` and
    /// the directory of the klatch binary `bin`. Fails, writing nothing, when the command is not allowed.
    pub fn resolved(self, project_dir: &Path, bin: &Path) -> Result<Self, String> {
        let Self::On { path, args } = self else {
            return Ok(self);
        };
        for arg in &args {
            ensure_receivers::check_arg(arg)?;
        }
        let repo = ensure_receivers::repo_root(project_dir);
        let real = ensure_receivers::resolve(&path, &repo, bin.parent())?;
        let path = real
            .to_str()
            .ok_or("the command path is not valid text")?
            .to_string();
        Ok(Self::On { path, args })
    }
}

pub(super) fn is_ensure_command(cmd: &str) -> bool {
    cmd.contains("klatch") && cmd.contains(MARK)
}

pub(super) fn is_ensure(hook: &Value) -> bool {
    hook.get("command")
        .and_then(Value::as_str)
        .is_some_and(is_ensure_command)
}

/// The command klatch's ensure-receivers hook runs for `event`.
fn command(bin: &str, event: &str, path: &str, args: &[String]) -> Result<String, String> {
    check_bin_path(bin)?;
    check_event_name(event)?;
    let mut cmd = format!(
        "{} ensure-receivers run --event {event} -- {path}",
        shell_path(bin)
    );
    for arg in args {
        cmd.push(' ');
        cmd.push_str(arg);
    }
    Ok(cmd)
}

/// The command the ensure-receivers hook runs, or none when it is not installed. Read only.
pub fn ensure_state(settings: &Value) -> Option<String> {
    let list = settings.pointer("/hooks/SessionStart")?.as_array()?;
    list.iter()
        .filter_map(|m| m.get("hooks").and_then(Value::as_array))
        .flatten()
        .filter(|h| is_ensure(h))
        .filter_map(|h| h.get("command").and_then(Value::as_str))
        .find_map(|c| c.split(" -- ").nth(1).map(str::to_string))
}

/// Put the ensure-receivers entries in the state asked for. Every other hook is left as it was.
pub fn set_ensure_receivers(settings: &mut Value, bin: &str, how: &Ensure) -> Result<(), String> {
    let (on, path, args) = match how {
        Ensure::Keep => return Ok(()),
        Ensure::Off => (false, "", &[][..]),
        Ensure::On { path, args } => (true, path.as_str(), args.as_slice()),
    };
    for event in EVENTS {
        if !on && event_absent(settings, event) {
            continue;
        }
        let cmd = command(bin, event, path, args)?;
        let hook = json!({"type": "command", "command": cmd, "timeout": HOOK_TIMEOUT_SECS});
        let hooks = hooks_of(settings)?;
        let list = event_list(hooks, event)?;
        if !sync_owned(list, &cmd, on, is_ensure) && on {
            list.push(json!({"hooks": [hook]}));
        } else if on {
            refresh_owned(list, is_ensure, &hook);
        }
        if list.is_empty() {
            hooks.remove(event);
        }
    }
    Ok(())
}

//! The channel check (#2784): when Claude Code has an MCP entry named klatch (found with `claude mcp get klatch`, never
//! by reading `~/.claude.json`, which holds credentials), run the same start check the server runs
//! (`klatch-server channel --check`, with the entry's own environment) and say whether it can start. Claude Code only
//! shows `Failed to connect` for a server that exits at once. No `claude` on PATH, or no such entry: nothing is said.

use super::{Report, Status};
use klatch::sync::within;
use std::path::{Path, PathBuf};
use std::time::Duration;

const LIMIT: Duration = Duration::from_secs(10);

/// The command, arguments and environment of a stdio entry, as `claude mcp get` prints them.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Entry {
    pub(super) command: String,
    pub(super) args: Vec<String>,
    pub(super) env: Vec<(String, String)>,
}

/// Read the text of `claude mcp get NAME`: `Command: X`, `Args: a b` and, under `Environment:`, `KEY=VALUE` lines.
pub(super) fn parse_entry(text: &str) -> Option<Entry> {
    let mut command = None;
    let mut args = Vec::new();
    let mut env = Vec::new();
    let mut in_env = false;
    for line in text.lines() {
        let t = line.trim();
        if let Some(v) = t.strip_prefix("Command:") {
            command = Some(v.trim().to_string());
            in_env = false;
        } else if let Some(v) = t.strip_prefix("Args:") {
            args = v.split_whitespace().map(String::from).collect();
            in_env = false;
        } else if t.starts_with("Environment:") {
            in_env = true;
        } else if in_env {
            match t.split_once('=') {
                Some((k, v)) if !k.is_empty() && !k.contains(' ') => {
                    env.push((k.to_string(), v.to_string()));
                }
                _ => in_env = false,
            }
        }
    }
    command
        .filter(|c| !c.is_empty())
        .map(|command| Entry { command, args, env })
}

/// Add one line for the klatch MCP entry, if there is one.
pub(super) fn check_channel(r: &mut Report, claude: Option<&Path>) {
    let Some(claude) = claude.map(Path::to_path_buf) else {
        return;
    };
    let got = within(LIMIT, move || {
        crate::init::channel::claude_command(&claude)
            .args(["mcp", "get", "klatch"])
            .stdin(std::process::Stdio::null())
            .output()
    });
    let Some(Ok(out)) = got else { return };
    if !out.status.success() {
        return;
    }
    let Some(entry) = parse_entry(&String::from_utf8_lossy(&out.stdout)) else {
        return;
    };
    if entry.args.first().map(String::as_str) != Some("channel") {
        return;
    }
    let (command, env) = (entry.command.clone(), entry.env.clone());
    let started = super::channel_start::dry_start(&command, env, LIMIT);
    match started {
        Some(Ok(o)) if o.status.success() => {
            r.add(Status::Ok, "channel: the klatch MCP entry can start", None);
        }
        Some(Ok(o)) => {
            let why = String::from_utf8_lossy(&o.stdout);
            let why = klatch::domain::flat(why.trim());
            r.add(
                Status::Warn,
                format!("channel: server cannot start: {why}"),
                Some("run `klatch init --channel` again (it sets KLATCH_NAME in the entry), or `claude mcp remove klatch`"),
            );
        }
        _ => r.add(
            Status::Warn,
            format!(
                "channel: server cannot start: {} did not run or did not answer",
                klatch::domain::shown(&entry.command)
            ),
            Some("run `klatch init --channel` again to point the entry at klatch-server"),
        ),
    }
}

/// The first executable called `claude` on PATH.
pub(super) fn find_claude() -> Option<PathBuf> {
    crate::init::channel::find_on_path("claude", std::env::var_os("PATH").as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TestDir;
    use std::os::unix::fs::PermissionsExt;

    fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
        let p = dir.join(name);
        std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    }

    fn lines(r: &Report) -> String {
        r.lines.iter().map(|l| format!("{}\n", l.1)).collect()
    }

    #[test]
    fn the_entry_text_is_parsed() {
        let e = parse_entry(
            "klatch:\n  Scope: Local config\n  Type: stdio\n  Command: /x/klatch-server\n  Args: channel\n  Environment:\n    KLATCH_HOME=/h\n    KLATCH_NAME=a\n",
        )
        .unwrap();
        assert_eq!(e.command, "/x/klatch-server");
        assert_eq!(e.args, ["channel"]);
        assert_eq!(e.env.len(), 2);
        assert!(parse_entry("No MCP server found").is_none());
    }

    #[test]
    fn no_claude_says_nothing() {
        let mut r = Report { lines: vec![] };
        check_channel(&mut r, None);
        assert!(r.lines.is_empty());
    }

    #[test]
    fn no_entry_says_nothing() {
        let d = TestDir::new("doc-chan-none");
        let claude = script(&d, "claude", "exit 1");
        let mut r = Report { lines: vec![] };
        check_channel(&mut r, Some(&claude));
        assert!(r.lines.is_empty());
    }

    #[test]
    fn an_entry_that_cannot_start_is_a_warning() {
        let d = TestDir::new("doc-chan-bad");
        let server = script(
            &d,
            "klatch-server",
            "echo 'cannot start: no member name given'; exit 1",
        );
        let claude = script(
            &d,
            "claude",
            &format!(
                "printf '  Command: {}\\n  Args: channel\\n'",
                server.display()
            ),
        );
        let mut r = Report { lines: vec![] };
        check_channel(&mut r, Some(&claude));
        assert!(r.lines[0].0 == Status::Warn, "{}", lines(&r));
        assert!(lines(&r).contains("server cannot start"), "{}", lines(&r));
        assert!(lines(&r).contains("no member name given"), "{}", lines(&r));
    }

    #[test]
    fn an_entry_that_can_start_is_ok_and_gets_its_own_env() {
        let d = TestDir::new("doc-chan-ok");
        let server = script(
            &d,
            "klatch-server",
            "[ \"$KLATCH_NAME\" = seat ] && { echo ok; exit 0; }; echo 'cannot start: x'; exit 1",
        );
        let claude = script(
            &d,
            "claude",
            &format!(
                "printf '  Command: {}\\n  Args: channel\\n  Environment:\\n    KLATCH_NAME=seat\\n'",
                server.display()
            ),
        );
        let mut r = Report { lines: vec![] };
        check_channel(&mut r, Some(&claude));
        assert!(r.lines[0].0 == Status::Ok, "{}", lines(&r));
    }
}

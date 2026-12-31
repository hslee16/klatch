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

/// One `KEY=VALUE` line of the environment block, or `None` when the block has ended (no `=`, or a key that is empty
/// or holds a space).
fn env_line(t: &str) -> Option<(String, String)> {
    let (k, v) = t.split_once('=')?;
    (!k.is_empty() && !k.contains(' ')).then(|| (k.to_string(), v.to_string()))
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
            in_env = env_line(t).map(|kv| env.push(kv)).is_some();
        }
    }
    command
        .filter(|c| !c.is_empty())
        .map(|command| Entry { command, args, env })
}

/// Add one line for the klatch MCP entry, if there is one.
pub(super) fn check_channel(
    r: &mut Report,
    claude: Option<&Path>,
    do_not_track: Option<&str>,
    settings_name: Option<&str>,
) {
    let Some(entry) = klatch_entry(claude) else {
        return;
    };
    if entry.args.first().map(String::as_str) != Some("channel") {
        return;
    }
    if klatch::harness::channel_flag::channels_off_by(do_not_track) {
        r.add(
            Status::Warn,
            "channel: DO_NOT_TRACK is set here; a Claude Code started from this environment shows \"Channels are not currently available\"",
            Some("start Claude Code with DO_NOT_TRACK=0 (or unset) for a session that should receive channel events"),
        );
    }
    report_start(r, &entry);
    report_name(r, &entry, settings_name);
}

/// The member the project's settings name (`env.KLATCH_NAME`, the local file first): what its hooks act as.
pub(super) fn settings_name(project_dir: &Path) -> Option<String> {
    ["settings.local.json", "settings.json"]
        .iter()
        .find_map(|file| {
            let path = project_dir.join(".claude").join(file);
            let settings = crate::init::read_settings(&path).ok()??;
            Some(
                settings
                    .get("env")?
                    .get("KLATCH_NAME")?
                    .as_str()?
                    .to_string(),
            )
        })
}

/// A warning when the entry watches another member than the settings name (#3499): nothing sent to the settings' name
/// is pushed.
fn report_name(r: &mut Report, entry: &Entry, settings_name: Option<&str>) {
    let value = |key: &str| {
        entry
            .env
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    };
    let (Some(watched), Some(own)) = (value("KLATCH_NAME"), settings_name) else {
        return;
    };
    if watched == own || !klatch::domain::valid_name(own) {
        return;
    }
    let home = match value("KLATCH_HOME") {
        Some(h) => format!("KLATCH_HOME={} ", klatch::domain::shown(h)),
        None => String::new(),
    };
    r.add(
        Status::Warn,
        format!(
            "channel: the klatch MCP entry watches {} but this project's settings name {own}: messages to {own} are not pushed",
            klatch::domain::shown(watched)
        ),
        Some(&format!(
            "`claude mcp remove klatch`, then `{home}klatch init --channel --name {own}` here, and restart the session"
        )),
    );
}

/// The klatch MCP entry of the `claude` on PATH, or `None` when there is no `claude`, it does not answer in time, or
/// it has no such entry.
fn klatch_entry(claude: Option<&Path>) -> Option<Entry> {
    let claude = claude.map(Path::to_path_buf)?;
    let got = within(LIMIT, move || {
        crate::init::channel::claude_command(&claude)
            .args(["mcp", "get", "klatch"])
            .stdin(std::process::Stdio::null())
            .output()
    });
    let Some(Ok(out)) = got else { return None };
    if !out.status.success() {
        return None;
    }
    parse_entry(&String::from_utf8_lossy(&out.stdout))
}

/// Run the entry's own start check and say whether it can start.
fn report_start(r: &mut Report, entry: &Entry) {
    let command = Path::new(&entry.command);
    if command.is_absolute() && !command.exists() {
        r.add(
            Status::Warn,
            format!(
                "channel: server cannot start: {} does not exist",
                klatch::domain::shown(&entry.command)
            ),
            Some("install klatch-server there (install/install.sh installs it beside klatch), then /mcp reconnect"),
        );
        return;
    }
    let started = super::channel_start::dry_start(&entry.command, entry.env.clone(), LIMIT);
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
    use klatch::harness::channel_flag::channels_off_by;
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
    fn do_not_track_turns_channels_off_unless_it_is_unset_empty_or_zero() {
        assert!(channels_off_by(Some("1")));
        assert!(channels_off_by(Some("true")));
        assert!(!channels_off_by(None));
        assert!(!channels_off_by(Some("")));
        assert!(!channels_off_by(Some("0")));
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
        check_channel(&mut r, None, None, None);
        assert!(r.lines.is_empty());
    }

    #[test]
    fn no_entry_says_nothing() {
        let d = TestDir::new("doc-chan-none");
        let claude = script(&d, "claude", "exit 1");
        let mut r = Report { lines: vec![] };
        check_channel(&mut r, Some(&claude), None, None);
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
        check_channel(&mut r, Some(&claude), None, None);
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
        check_channel(&mut r, Some(&claude), None, None);
        assert!(r.lines[0].0 == Status::Ok, "{}", lines(&r));
    }

    #[test]
    fn a_set_do_not_track_adds_a_warning_beside_the_entry_that_can_start() {
        let d = TestDir::new("doc-chan-dnt");
        let server = script(&d, "klatch-server", "echo ok; exit 0");
        let claude = script(
            &d,
            "claude",
            &format!(
                "printf '  Command: {}\\n  Args: channel\\n'",
                server.display()
            ),
        );
        let mut r = Report { lines: vec![] };
        check_channel(&mut r, Some(&claude), Some("1"), None);
        let text = lines(&r);
        assert!(
            text.contains("DO_NOT_TRACK") && text.contains("can start"),
            "{text}"
        );
        assert!(r.lines.iter().any(|l| l.0 == Status::Warn), "{text}");
    }

    #[test]
    fn an_entry_whose_command_is_missing_names_the_path() {
        let d = TestDir::new("doc-chan-missing");
        let server = d.join("klatch-server");
        let claude = script(
            &d,
            "claude",
            &format!(
                "printf '  Command: {}\\n  Args: channel\\n'",
                server.display()
            ),
        );
        let mut r = Report { lines: vec![] };
        check_channel(&mut r, Some(&claude), None, None);
        assert!(r.lines[0].0 == Status::Warn, "{}", lines(&r));
        let text = lines(&r);
        assert!(
            text.contains(&server.display().to_string()) && text.contains("does not exist"),
            "{text}"
        );
    }

    #[test]
    fn an_entry_that_watches_another_name_than_the_settings_is_a_warning() {
        let d = TestDir::new("doc-chan-name");
        std::fs::create_dir_all(d.join(".claude")).unwrap();
        let file = d.join(".claude/settings.local.json");
        std::fs::write(&file, r#"{"env":{"KLATCH_NAME":"localrig2"}}"#).unwrap();
        assert_eq!(settings_name(&d).as_deref(), Some("localrig2"));
        let server = script(&d, "klatch-server", "echo ok; exit 0");
        let claude = script(
            &d,
            "claude",
            &format!(
                "printf '  Command: {}\\n  Args: channel\\n  Environment:\\n    KLATCH_HOME=/h\\n    KLATCH_NAME=localrig\\n'",
                server.display()
            ),
        );
        let mut r = Report { lines: vec![] };
        check_channel(&mut r, Some(&claude), None, Some("localrig2"));
        let out = lines(&r);
        assert!(out.contains("watches localrig"), "{out}");
        assert!(r.lines.iter().any(|l| l.0 == Status::Warn), "{out}");
        let mut same = Report { lines: vec![] };
        check_channel(&mut same, Some(&claude), None, Some("localrig"));
        assert!(
            same.lines.iter().all(|l| l.0 == Status::Ok),
            "{}",
            lines(&same)
        );
    }
}

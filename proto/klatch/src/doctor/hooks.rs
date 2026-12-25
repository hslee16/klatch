//! The hook checks: whether klatch's hooks in the Claude Code settings point at this binary, and which are on.

use super::{Report, Status};
use crate::codex::Source;
use crate::init::{HookKind, hook_program, installed_hooks};
use klatch::domain::{shown, shown_path};
use klatch::harness::hooks_pointer::{read_settings_text, root_local_settings};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// The settings file's content, if it exists and parses; `Err` says why not.
fn settings(path: &Path) -> Result<Option<Value>, String> {
    if !path.exists() {
        return Ok(None);
    }
    let text = read_settings_text(path).map_err(|e| e.to_string())?;
    serde_json::from_str(&text)
        .map(Some)
        .map_err(|e| format!("not valid JSON ({e})"))
}

/// A settings file that may hold klatch's hooks.
struct Place {
    label: &'static str,
    path: PathBuf,
    /// The `klatch init` that rewrites it.
    fix: String,
    /// Said after an ok line, when the file is read only under a condition.
    note: &'static str,
}

fn place(label: &'static str, path: PathBuf) -> Place {
    Place {
        label,
        path,
        fix: format!("run klatch init --scope {label} again"),
        note: "",
    }
}

/// The settings files that may hold klatch's hooks, labelled by scope.
fn settings_places(project_dir: &Path, home: Option<&Path>) -> Vec<Place> {
    let mut places = vec![place(
        "project",
        project_dir.join(".claude").join("settings.local.json"),
    )];
    // Claude Code also reads the local file at the repository root, or a worktree's main checkout (#2922)
    if let Some(path) = root_local_settings(project_dir, home)
        && let Some(root) = path.parent().and_then(Path::parent)
    {
        // in a plain subdirectory the nearest `.git` is the root's own; anywhere else this is a worktree
        let in_root = project_dir.canonicalize().is_ok_and(|d| {
            d.ancestors()
                .find(|a| a.join(".git").exists())
                .is_some_and(|a| a == root)
        });
        places.push(Place {
            label: if in_root {
                "project, repository root"
            } else {
                "project, main checkout"
            },
            fix: format!(
                "run klatch init --scope project in {} again",
                shown_path(root)
            ),
            note: "; Claude Code 2.1.211 or later reads it from here",
            path,
        });
    }
    if let Some(h) = home {
        places.push(place("user", h.join(".claude").join("settings.json")));
    }
    places
}

type Installed = Vec<(String, String, HookKind)>;

/// The worst thing wrong with the installed hooks, each an (event, command): a program that does not exist (reported
/// at once), else the first one that is not this binary.
fn hook_problem<'a>(
    installed: impl IntoIterator<Item = (&'a str, &'a str)>,
    exe: &Path,
) -> Option<(Status, String)> {
    let mut problem = None;
    for (event, cmd) in installed {
        let program = hook_program(cmd);
        if !Path::new(program).is_file() {
            return Some((
                Status::Fail,
                format!(
                    "the {event} hook runs {}, which does not exist",
                    shown(program)
                ),
            ));
        }
        let same = std::fs::canonicalize(program).ok() == std::fs::canonicalize(exe).ok();
        if !same && problem.is_none() {
            problem = Some((
                Status::Warn,
                format!(
                    "the {event} hook runs {}, not this binary ({})",
                    shown(program),
                    shown_path(exe)
                ),
            ));
        }
    }
    problem
}

/// The line for one settings file whose hooks are installed.
fn report_place(r: &mut Report, place: &Place, installed: &Installed, exe: &Path) {
    let Place {
        label,
        path,
        fix,
        note,
    } = place;
    let commands = installed.iter().map(|h| (h.0.as_str(), h.1.as_str()));
    match hook_problem(commands, exe) {
        Some((status, why)) => r.add(
            status,
            format!("hooks ({label}): {why}"),
            Some(&format!("{fix}; it rewrites the path to this binary")),
        ),
        None => {
            let mut events: Vec<&str> = installed.iter().map(|h| h.0.as_str()).collect();
            events.sort_unstable();
            events.dedup();
            r.add(
                Status::Ok,
                format!(
                    "hooks ({label}): klatch runs on {} from {}{note}",
                    events.join(", "),
                    shown_path(path)
                ),
                None,
            );
        }
    }
}

/// The programs klatch's hooks in the Codex files run (#1416): the same two findings as for Claude Code's settings.
/// A program named without a path is looked up on the PATH by whoever runs the hook, which doctor does not do, so it
/// is not judged. Nothing is said when all is well (the trust lines name these files already).
pub(super) fn check_codex_programs(
    r: &mut Report,
    project_dir: &Path,
    home: Option<&Path>,
    exe: &Path,
) {
    let Some(codex_home) = crate::codex::codex_home(std::env::var_os("CODEX_HOME"), home) else {
        return;
    };
    for hooks in crate::codex::klatch_hooks(&codex_home, Some(project_dir)) {
        let absolute = hooks
            .commands
            .iter()
            .filter(|(_, cmd)| Path::new(hook_program(cmd)).is_absolute())
            .map(|(event, cmd)| (event.as_str(), cmd.as_str()));
        let Some((status, why)) = hook_problem(absolute, exe) else {
            continue;
        };
        let file = shown_path(&hooks.file);
        let fix = match hooks.source {
            Source::User => "run klatch init --codex again; it rewrites the path to this binary, then trust the hooks again in /hooks".to_string(),
            Source::Inline | Source::Project => format!(
                "edit {file} by hand (klatch init --codex writes only the hooks.json in the Codex home), then trust the hooks again in /hooks"
            ),
        };
        r.add(
            status,
            format!("codex hook path: in {file}, {why}"),
            Some(&fix),
        );
    }
}

/// Which optional hooks one settings file turns on.
#[derive(Default, Clone, Copy)]
struct Optional {
    wake: bool,
    wake_inbox: bool,
    /// `crossSessionInbound` when it is `refuse` or `hold`: what Claude Code does with a message from another session.
    inbound: Option<&'static str>,
    enforce: bool,
    pre_edit: bool,
}

/// Check one settings file. `None` when it holds no klatch hooks (or none could be read, which is said first).
fn check_place(r: &mut Report, place: &Place, exe: &Path) -> Option<Optional> {
    let Place { label, path, .. } = place;
    let value = match settings(path) {
        Ok(Some(v)) => v,
        Ok(None) => return None,
        Err(e) => {
            r.add(
                Status::Warn,
                format!(
                    "hooks ({label}): {} could not be read: {e}",
                    shown_path(path)
                ),
                None,
            );
            return None;
        }
    };
    let installed = installed_hooks(&value);
    if installed.is_empty() {
        return None;
    }
    let on = |kind| installed.iter().any(|h| h.2 == kind);
    let inbound = match value.get("crossSessionInbound").and_then(Value::as_str) {
        Some("refuse") => Some("refuse"),
        Some("hold") => Some("hold"),
        _ => None,
    };
    let found = Optional {
        wake: on(HookKind::Wake),
        wake_inbox: on(HookKind::WakeInbox),
        inbound,
        enforce: on(HookKind::Enforce),
        pre_edit: on(HookKind::PreEdit),
    };
    report_place(r, place, &installed, exe);
    Some(found)
}

/// `None` with no klatch hooks installed, else whether the inbox wake is among them (the ladder line, #3251).
pub(super) fn check_hooks(
    r: &mut Report,
    project_dir: &Path,
    home: Option<&Path>,
    exe: &Path,
) -> Option<bool> {
    let mut found: Option<Optional> = None;
    for place in settings_places(project_dir, home) {
        if let Some(here) = check_place(r, &place, exe) {
            let all = found.get_or_insert_with(Optional::default);
            all.wake |= here.wake;
            all.wake_inbox |= here.wake_inbox;
            all.inbound = all.inbound.or(here.inbound);
            all.enforce |= here.enforce;
            all.pre_edit |= here.pre_edit;
        }
    }
    let Some(on) = found else {
        r.add(
            Status::Warn,
            "hooks: klatch's hooks are not installed in the project or user settings (they are only needed for Claude Code sessions)",
            Some("klatch init"),
        );
        return None;
    };
    report_wake(r, on.wake);
    report_wake_inbox(r, on.wake_inbox, on.inbound);
    report_switch(r, "enforce", on.enforce, "--enforce");
    report_switch(r, "pre-edit-warn", on.pre_edit, "--pre-edit-warn");
    Some(on.wake_inbox)
}

/// The wake switch, with what being without it means (#2324): the other hooks are pull only, so nothing reaches a
/// session that is idle.
fn report_wake(r: &mut Report, on: bool) {
    if on {
        // retired in #3168: the asyncRewake watcher stops after 3500 s, so a session idle for longer is deaf
        r.add(
            Status::Warn,
            "wake hook: on, but retired (its watcher stops after 3500 s, so a long idle session is deaf)".to_string(),
            Some("run `klatch init --no-wake --wake-inbox` (the inbox wake needs Claude Code 2.1.224 or later)"),
        );
    } else {
        r.add(
            Status::Ok,
            format!(
                "wake hook: off ({})",
                klatch::harness::wake_row("claude-code").note
            ),
            None,
        );
    }
}
/// The inbox wake (#3168): on or off, the Claude Code version it needs, and a warning when `crossSessionInbound` is
/// `refuse` or `hold` (the measurements of #3167 did not run with either, so it may stop the wake).
fn report_wake_inbox(r: &mut Report, on: bool, inbound: Option<&str>) {
    if !on {
        report_switch(r, "wake-inbox", false, "--wake-inbox");
        return;
    }
    r.add(
        Status::Ok,
        "wake-inbox hook: on (needs Claude Code 2.1.224 or later; wakes an idle session through its own inbox socket)",
        None,
    );
    if let Some(value) = inbound {
        r.add(
            Status::Warn,
            format!("wake-inbox: crossSessionInbound is \"{value}\"; the inbox wake was never measured with it and Claude Code may drop or hold its message"),
            Some("set crossSessionInbound to \"accept\" in the settings, or check that an idle session still wakes"),
        );
    }
}

/// The line saying whether an optional hook is on, and the flag that turns it on.
fn report_switch(r: &mut Report, name: &str, on: bool, flag: &str) {
    let state = if on {
        "on".to_string()
    } else {
        format!("off (klatch init {flag} turns it on)")
    };
    r.add(Status::Ok, format!("{name} hook: {state}"), None);
}

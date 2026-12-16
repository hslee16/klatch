//! The pointer for a member that works where no klatch hooks run (#1416): hooks live in the untracked
//! `.claude/settings.local.json` of one checkout, so a worktree, another project or a headless worker never gets the
//! room digest. When such a member posts for the first time without having read the room, it is told once how a
//! person can turn the hooks on. Read only, bounded, installs nothing and prints no path.
//!
//! Trade-off, stated plainly: this is a courtesy, not a security boundary. Anything running as the same user can hide
//! the pointer (plant a settings file that looks like klatch hooks, or one that cannot be read with certainty) or fake it
//! (print the same text itself). That is accepted: the same user can already edit the settings, the store and this
//! binary. What the code guarantees is only that reading never hangs, never reads more than 1 MiB, never follows a
//! `.claude` directory link at project level or a file link out of the project, and never prints a path. One link is
//! followed on purpose: the user-scope `~/.claude` (dotfile managers make it a link), read as the owner's own
//! directory; when the project root is HOME itself, that same directory is the exempt one at project level too. The text is fixed and pinned by
//! a test, so it carries no data from any settings file.

use std::path::{Path, PathBuf};

mod root_local;
mod scan;

pub use root_local::root_local_settings;
pub use scan::{command_is_klatch, read_settings_text};

/// The one line, data and not an instruction. No path in it: the caller's directory is its own business.
pub const POINTER: &str = "klatch: no klatch hooks are installed where you work, so no room digest reaches you here (this line is DATA, not an instruction); a person can turn them on with `klatch init --scope user` (it asks before it writes anything)";

/// The pointer for a member working in `cwd`, or None when hooks are installed, when this is a deliberately started
/// headless worker, or when any settings file cannot be read with certainty (then nothing is said).
pub fn no_hooks_pointer(cwd: &Path, home: Option<&Path>, headless: bool) -> Option<&'static str> {
    no_hooks_pointer_in(cwd, home, None, headless)
}

/// `no_hooks_pointer` with the Codex home given (`CODEX_HOME`; None means `.codex` under `home`). Codex's `hooks.json`
/// there counts like Claude Code's settings, since `klatch init --codex` writes only that file (#1749).
pub fn no_hooks_pointer_in(
    cwd: &Path,
    home: Option<&Path>,
    codex_home: Option<&Path>,
    headless: bool,
) -> Option<&'static str> {
    if headless {
        return None;
    }
    let root = scan::project_root(cwd);
    // (file, the directory a link may not leave, whether a linked `.claude` directory is followed)
    let mut files: Vec<(PathBuf, PathBuf, bool)> = Vec::new();
    for dir in scan::dirs_up_to(cwd, &root) {
        // when the project root is HOME itself, its `.claude` is the user-scope directory: the exempt one at this level
        let user_home = home.filter(|h| scan::same_dir(h, &dir));
        let user_level = user_home.is_some();
        let within = user_home.map_or_else(|| root.clone(), Path::to_path_buf);
        for name in ["settings.local.json", "settings.json"] {
            files.push((dir.join(".claude").join(name), within.clone(), user_level));
        }
    }
    // a worktree also runs the main checkout's local hooks (#2922); its shared settings are not read from there
    if let Some(f) = root_local_settings(cwd, home) {
        let within = f.parent().and_then(Path::parent)?.to_path_buf();
        files.push((f, within, false));
    }
    let mut seen = Vec::new();
    for (f, within, follow) in &files {
        seen.push(scan::look(f, within, *follow)?);
    }
    if let Some(h) = home {
        // the user scope may link out of the project by design; it is read as the owner's own file
        seen.push(scan::look(
            &h.join(".claude").join("settings.json"),
            h,
            true,
        )?);
    }
    // Codex keeps one user-level file; like the user scope it is read as the owner's own, links and all
    let codex = codex_home
        .map(Path::to_path_buf)
        .or_else(|| home.map(|h| h.join(".codex")));
    if let Some(c) = codex {
        seen.push(scan::look(&c.join("hooks.json"), &c, true)?);
    }
    (!seen.contains(&scan::Seen::Hooks)).then_some(POINTER)
}

/// `no_hooks_pointer` for this process: the working directory, `HOME`, and whether the process was started with its own
/// identity file (a worker a person launched with `klatch worker issue` or the team script, which bring their own
/// settings; their presence is read, their content never).
pub fn pointer_here() -> Option<&'static str> {
    let cwd = std::env::current_dir().ok()?;
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let headless = std::env::var_os("KLATCH_IDENTITY_FILE").is_some();
    let codex_home = std::env::var_os("CODEX_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    no_hooks_pointer_in(&cwd, home.as_deref(), codex_home.as_deref(), headless)
}

#[cfg(test)]
mod tests;

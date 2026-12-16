//! The second local settings file Claude Code reads (#2922): from a subdirectory of a repository it also reads
//! `.claude/settings.local.json` at the repository root, and from a linked worktree the one at the main checkout's root
//! (hooks included, checked with Claude Code 2.1.349; documented from 2.1.211). The shared `.claude/settings.json`
//! there is not read. The documented exceptions (Windows, a root that is HOME, a root, `.git` or `.claude` owned by
//! another user) give None, and so does any git layout that cannot be read with certainty.

use super::scan::{project_root, same_dir};
use std::path::{Path, PathBuf};

/// The most a `.git` pointer, `commondir` or `gitdir` file may hold; real ones are a path of a line.
const MAX_POINTER_BYTES: u64 = 4096;

/// The settings file at the repository root (a worktree's: the main checkout's) that Claude Code reads for a session
/// started in `cwd`, or None when it reads none besides `cwd`'s own. Nothing says the file exists.
pub fn root_local_settings(cwd: &Path, home: Option<&Path>) -> Option<PathBuf> {
    if cfg!(windows) {
        return None;
    }
    let cwd = std::fs::canonicalize(cwd).ok()?;
    let top = project_root(&cwd);
    let root = if top.join(".git").is_dir() {
        top
    } else {
        main_checkout(&top)?
    };
    if same_dir(&root, &cwd) || home.is_some_and(|h| same_dir(h, &root)) {
        return None;
    }
    let mine = [root.clone(), root.join(".git"), root.join(".claude")]
        .iter()
        .all(|p| owned_by_me(p));
    mine.then(|| root.join(".claude").join("settings.local.json"))
}

/// The root a `.git` file stands for: the main checkout of a linked worktree, or `top` itself when it has no
/// `commondir` (a submodule, a separate git directory). A worktree must be listed back by the repository it names, so
/// a directory cannot borrow another repository's settings by naming its git directory.
fn main_checkout(top: &Path) -> Option<PathBuf> {
    let text = read_small(&top.join(".git"))?;
    let target = text.lines().next()?.trim().strip_prefix("gitdir:")?.trim();
    if target.is_empty() {
        return None;
    }
    let gitdir = std::fs::canonicalize(top.join(target)).ok()?;
    let Some(rel) = read_small(&gitdir.join("commondir")) else {
        return Some(top.to_path_buf());
    };
    let common = std::fs::canonicalize(gitdir.join(rel.trim())).ok()?;
    let back = read_small(&gitdir.join("gitdir"))?;
    let listed = gitdir.parent()? == common.join("worktrees")
        && same_dir(&gitdir.join(back.trim()), &top.join(".git"));
    // a bare repository under another name has no main checkout
    let named = common.file_name()? == ".git";
    (listed && named).then(|| common.parent().map(Path::to_path_buf))?
}

fn read_small(path: &Path) -> Option<String> {
    crate::bounded_read::read_file_capped(path, MAX_POINTER_BYTES)
}

/// Whether this user owns `path`. A path that is not there owns nothing to read, so it does not count against.
#[cfg(unix)]
fn owned_by_me(path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    // SAFETY: geteuid has no preconditions and cannot fail
    let me = unsafe { libc::geteuid() };
    match std::fs::metadata(path) {
        Ok(m) => m.uid() == me,
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    }
}

#[cfg(not(unix))]
fn owned_by_me(_path: &Path) -> bool {
    false
}

#[cfg(all(test, unix))]
mod tests;

//! The one writer for every file `klatch init`, `init --codex`, `consent` and `init --uninstall` put into a user's or
//! project's Claude Code or Codex directory (#1722). Such a file may hold tokens or hook commands its owner kept
//! private, so a rewrite never loosens it: the temp file beside it is created with the final mode (never wider, even for
//! an instant), filled, synced, and renamed over the original. Ownership is left to the OS; nothing is chowned.

use std::io::Write;
use std::path::{Path, PathBuf};

/// A newly created file is 0600 inside a directory only its owner can enter or read, else the usual 0644.
#[cfg(unix)]
const PRIVATE: u32 = 0o600;
#[cfg(unix)]
const OPEN: u32 = 0o644;

/// Follow a symlinked settings file to the file it names, so the rewrite replaces that file and the link stays a link
/// (dotfile managers keep settings this way). A dangling link resolves to where it points, and that file is created.
fn resolve(path: &Path) -> PathBuf {
    let mut path = path.to_path_buf();
    for _ in 0..16 {
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            break;
        };
        if !meta.file_type().is_symlink() {
            break;
        }
        let Ok(to) = std::fs::read_link(&path) else {
            break;
        };
        path = match path.parent() {
            Some(dir) => dir.join(to),
            None => to,
        };
    }
    path
}

/// The mode the new file gets: the existing file's mode, else 0600 in a private directory, else 0644.
#[cfg(unix)]
fn mode_for(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    if let Ok(meta) = std::fs::metadata(path) {
        return meta.permissions().mode() & 0o7777;
    }
    let private_dir = path
        .parent()
        .and_then(|d| std::fs::metadata(d).ok())
        .is_some_and(|m| m.permissions().mode() & 0o077 == 0);
    if private_dir { PRIVATE } else { OPEN }
}

/// Create the temp file fresh (a stale one, or a planted link, is removed first, never written through) with `mode`
/// from its first moment: the open applies it, and `set_permissions` makes it exact whatever the umask took away.
#[cfg(unix)]
fn create_temp(tmp: &Path, mode: u32) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let _ = std::fs::remove_file(tmp);
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(tmp)?;
    file.set_permissions(std::fs::Permissions::from_mode(mode))?;
    Ok(file)
}

#[cfg(not(unix))]
fn create_temp(tmp: &Path, _mode: u32) -> std::io::Result<std::fs::File> {
    let _ = std::fs::remove_file(tmp);
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(tmp)
}

#[cfg(not(unix))]
fn mode_for(_path: &Path) -> u32 {
    0
}

/// Write `text` to `path` whole or not at all, keeping the file's mode and any symlink to it. The temp file is beside
/// the target, so the rename stays on one filesystem; on any error it is removed and the original is untouched.
pub(crate) fn write_keeping_mode(path: &Path, text: &str) -> std::io::Result<()> {
    let target = resolve(path);
    if let Some(dir) = target.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mode = mode_for(&target);
    let mut tmp = target.clone().into_os_string();
    tmp.push(".klatch-tmp");
    let tmp = PathBuf::from(tmp);
    let done = (|| {
        let mut file = create_temp(&tmp, mode)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&tmp, &target)
    })();
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    done
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn dir(name: &str) -> crate::test_dir::TestDir {
        crate::test_dir::TestDir::new(name)
    }

    #[test]
    fn the_temp_file_has_the_final_mode_while_it_is_still_empty() {
        let d = dir("temp");
        let f = create_temp(&d.join("t"), 0o600).unwrap();
        let meta = f.metadata().unwrap();
        assert_eq!(meta.len(), 0);
        assert_eq!(meta.permissions().mode() & 0o7777, 0o600);
    }

    #[test]
    fn a_failed_write_leaves_the_original_and_no_temp() {
        let d = dir("fail");
        let f = d.join("s.json");
        std::fs::write(&f, "old").unwrap();
        // The target's own path is a directory name clash: renaming a file over a directory fails.
        let clash = d.join("c.json");
        std::fs::create_dir_all(clash.join("inner")).unwrap();
        assert!(write_keeping_mode(&clash, "new").is_err());
        assert!(!d.join("c.json.klatch-tmp").exists());
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "old");
    }
}

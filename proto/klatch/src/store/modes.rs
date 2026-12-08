//! Who may read the store's files (#2148). The store is encrypted, but its files show sizes and activity times, and the
//! key file beside it is 0600 in a 0700 directory, so the store follows: a directory klatch makes is 0700, and the
//! database, its sidecar files (`-wal`, `-shm`, `-journal`) and the wake lock files are 0600, whatever the umask.
//! Unix only; elsewhere the functions that change a mode do nothing and `too_open` finds nothing.
//!
//! What klatch owns it tightens: the store files whenever it opens the store, and a directory only when klatch makes it
//! or it is the default `~/.klatch`. A directory the operator chose with `KLATCH_HOME` and made themselves is left
//! alone, because it may be shared on purpose; `klatch doctor` warns about it, with the fix (`too_open`).

use std::path::{Path, PathBuf};

/// The suffixes of the files SQLite keeps beside the database.
const SIDECARS: [&str; 3] = ["-wal", "-shm", "-journal"];

/// The database and the sidecar files that exist.
pub fn store_files(db: &Path) -> Vec<PathBuf> {
    let mut all = vec![db.to_path_buf()];
    for suffix in SIDECARS {
        let mut name = db.as_os_str().to_os_string();
        name.push(suffix);
        all.push(PathBuf::from(name));
    }
    all.retain(|p| p.exists());
    all
}

/// Make the store directory: a new one is 0700 (parents klatch has to make as well). An existing one is tightened to
/// 0700 only when `default` says it is klatch's own `~/.klatch`.
pub fn make_home(dir: &Path, default: bool) -> std::io::Result<()> {
    if dir.exists() {
        if default {
            tighten(dir, 0o700);
        }
        return Ok(());
    }
    create_private_dir(dir)
}

#[cfg(unix)]
fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
}

#[cfg(not(unix))]
fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)
}

/// Make the database file before SQLite does, 0600, so that it and the sidecar files SQLite makes from its mode
/// (`-wal`, `-shm`, `-journal` take the mode of the database file) are private from the first instant. An empty file is
/// a valid new database. Failure is ignored: the open that follows reports whatever is really wrong.
pub fn precreate_private(db: &Path) {
    if !db.exists() {
        create_private_file(db);
    }
}

#[cfg(unix)]
fn create_private_file(path: &Path) {
    use std::os::unix::fs::OpenOptionsExt;
    let _ = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(path);
}

#[cfg(not(unix))]
fn create_private_file(_path: &Path) {}

/// Take group and other access away from the database and its sidecar files. Failure (not the owner, a file that
/// went away) is ignored; `klatch doctor` reports what is still open.
pub fn tighten_store_files(db: &Path) {
    for f in store_files(db) {
        tighten(&f, 0o600);
    }
}

/// Set `path` to `mode` if it gives group or others any access now. Never widens.
#[cfg(unix)]
fn tighten(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    let Ok(meta) = std::fs::metadata(path) else {
        return;
    };
    let now = meta.permissions().mode();
    if now & 0o077 != 0 {
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(now & mode));
    }
}

#[cfg(not(unix))]
fn tighten(_path: &Path, _mode: u32) {}

/// Write a small file that only its owner may read (a wake lock): created 0600, and 0600 when it already exists.
pub fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    std::fs::write(path, text)?;
    tighten(path, 0o600);
    Ok(())
}

/// Whether the modes of `path` say this user may not write it (#2386): ours without the owner's write bit, or another
/// user's with no group or other write bit. Reads metadata only, so it also serves a directory and opens no
/// descriptor. It knows nothing of ACLs or group membership, and says no for root and where there are no Unix modes.
#[cfg(unix)]
pub fn denied_by_mode(path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let me = crate::harness::this_uid();
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    let may_write = if meta.uid() == me { 0o200 } else { 0o022 };
    me != 0 && meta.mode() & may_write == 0
}

#[cfg(not(unix))]
pub fn denied_by_mode(_path: &Path) -> bool {
    false
}

/// The directory a file is in; `.` for a bare name.
fn dir_of(path: &Path) -> &Path {
    path.parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

/// What of an existing store this user cannot write (#2386), so that commands that write fail: the database and its
/// sidecar files, each opened for writing and closed at once (nothing is written; this also sees a read-only volume),
/// and their directory, judged by `denied_by_mode` because SQLite makes the sidecar files there. A symbolic link is
/// followed first, as SQLite does. Each entry says what it is and why. For `klatch doctor`, which calls it while no
/// connection is open in the process (closing a descriptor drops the process's locks on that file).
pub fn not_writable(db: &Path) -> Vec<(PathBuf, String)> {
    let db = std::fs::canonicalize(db).unwrap_or_else(|_| db.to_path_buf());
    let mut found: Vec<(PathBuf, String)> = store_files(&db)
        .into_iter()
        .filter(|f| f.is_file())
        .filter_map(|f| {
            let refused = std::fs::OpenOptions::new().write(true).open(&f).err()?;
            Some((f, refused.to_string()))
        })
        .collect();
    let dir = dir_of(&db);
    if denied_by_mode(dir) {
        found.push((dir.to_path_buf(), "the directory".to_string()));
    }
    found
}

/// For a store that does not exist yet (#2386): the nearest existing parent of `db` that keeps it from being made,
/// because its mode refuses a write or it is no directory.
pub fn blocks_creation(db: &Path) -> Option<PathBuf> {
    let nearest = db
        .ancestors()
        .skip(1)
        .map(|p| {
            if p.as_os_str().is_empty() {
                Path::new(".")
            } else {
                p
            }
        })
        .find(|p| p.exists())?;
    (!nearest.is_dir() || denied_by_mode(nearest)).then(|| nearest.to_path_buf())
}

/// The store directory, the store files and the wake lock files that group or others can read, with their modes.
/// Nothing on a platform without Unix modes. Reads metadata only.
pub fn too_open(db: &Path) -> Vec<(PathBuf, u32)> {
    let mut paths = store_files(db);
    if let Some(dir) = db.parent().filter(|d| !d.as_os_str().is_empty()) {
        paths.push(dir.to_path_buf());
        if let Ok(entries) = std::fs::read_dir(dir) {
            for e in entries.flatten() {
                let name = e.file_name();
                let name = name.to_string_lossy();
                if name.starts_with("wake-") && name.ends_with(".lock") {
                    paths.push(e.path());
                }
            }
        }
    }
    paths
        .into_iter()
        .filter_map(|p| open_mode(&p).map(|m| (p, m)))
        .collect()
}

#[cfg(unix)]
fn open_mode(path: &Path) -> Option<u32> {
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(path).ok()?.permissions().mode() & 0o777;
    (mode & 0o077 != 0).then_some(mode)
}

#[cfg(not(unix))]
fn open_mode(_path: &Path) -> Option<u32> {
    None
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::store::test_dir::TestDir;
    use std::os::unix::fs::PermissionsExt;

    fn mode(p: &Path) -> u32 {
        std::fs::metadata(p).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn a_new_directory_is_0700_with_its_new_parents() {
        let t = TestDir::new("modes-new");
        let dir = t.join("a/b");
        make_home(&dir, false).unwrap();
        assert_eq!((mode(&dir), mode(&t.join("a"))), (0o700, 0o700));
    }

    #[test]
    fn an_existing_directory_is_tightened_only_when_it_is_the_default() {
        let t = TestDir::new("modes-existing");
        let dir = t.join("d");
        std::fs::create_dir(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        make_home(&dir, false).unwrap();
        assert_eq!(mode(&dir), 0o755);
        make_home(&dir, true).unwrap();
        assert_eq!(mode(&dir), 0o700);
    }

    #[test]
    fn tightening_never_widens_and_leaves_owner_bits() {
        let t = TestDir::new("modes-narrow");
        let f = t.join("rooms.db");
        std::fs::write(&f, "x").unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o400)).unwrap();
        tighten_store_files(&f);
        assert_eq!(mode(&f), 0o400);
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o664)).unwrap();
        tighten_store_files(&f);
        assert_eq!(mode(&f), 0o600);
    }

    #[test]
    fn precreate_makes_a_0600_file_and_never_touches_an_existing_one() {
        let t = TestDir::new("modes-pre");
        let f = t.join("rooms.db");
        precreate_private(&f);
        assert_eq!(mode(&f), 0o600);
        std::fs::write(&f, "data").unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o640)).unwrap();
        precreate_private(&f);
        assert_eq!(mode(&f), 0o640);
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "data");
    }

    #[test]
    fn too_open_lists_the_directory_the_files_and_the_wake_locks() {
        let t = TestDir::new("modes-open");
        let db = t.join("rooms.db");
        for n in ["rooms.db", "rooms.db-wal", "wake-a.lock", "other.txt"] {
            std::fs::write(t.join(n), "").unwrap();
            std::fs::set_permissions(t.join(n), std::fs::Permissions::from_mode(0o644)).unwrap();
        }
        std::fs::set_permissions(&*t, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut names: Vec<String> = too_open(&db)
            .iter()
            .map(|(p, _)| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names.len(), 4);
        assert!(!names.contains(&"other.txt".to_string()));
        std::fs::set_permissions(&*t, std::fs::Permissions::from_mode(0o700)).unwrap();
        for n in ["rooms.db", "rooms.db-wal", "wake-a.lock"] {
            std::fs::set_permissions(t.join(n), std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        assert!(too_open(&db).is_empty());
    }
}

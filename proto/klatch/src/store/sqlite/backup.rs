//! An encrypted copy of the whole store.

use super::{SqliteStore, be};
use crate::domain::{Error, Result, shown_path};
use crate::keys::Key;
use rusqlite::params;
use std::path::Path;

impl SqliteStore {
    /// Write an encrypted copy of the whole store to `out` (a backup or archive), under `key`. It never overwrites an
    /// existing file, builds the copy beside the target and checks that it opens before putting it in place, so a
    /// failure leaves nothing half written.
    pub fn backup_to(&self, out: &Path, key: &Key) -> Result<()> {
        self.backup_to_hooked(out, key, &|_| {})
    }

    /// `backup_to` with a hook that runs after the copy is checked and before it is put in place; it gets the partial
    /// path. A test uses it to make a file appear in that window, deterministically (#2374).
    pub(crate) fn backup_to_hooked(
        &self,
        out: &Path,
        key: &Key,
        before_place: &dyn Fn(&Path),
    ) -> Result<()> {
        if out.exists() {
            return Err(already_exists(out));
        }
        // one partial per backup: two runs to the same target must not remove or reuse each other's file (#2374,
        // as #598 did for archives). The process id separates processes, the counter separates threads.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut partial = out.as_os_str().to_owned();
        partial.push(format!(".{}.{n}.partial", std::process::id()));
        let partial = std::path::PathBuf::from(partial);
        // created 0600 before SQLite sees it, so the copy is never readable by others, even briefly
        create_private(&partial)?;
        let result = (|| -> Result<()> {
            self.conn
                .execute(
                    "ATTACH DATABASE ?1 AS bk KEY ?2",
                    params![partial.to_string_lossy(), key.sqlcipher_pragma().as_str()],
                )
                .map_err(be)?;
            self.conn
                .query_row("SELECT sqlcipher_export('bk')", [], |_| Ok(()))
                .map_err(be)?;
            let version: i64 = self
                .conn
                .query_row("PRAGMA main.user_version", [], |r| r.get(0))
                .map_err(be)?;
            self.conn
                .execute_batch(&format!(
                    "PRAGMA bk.user_version = {version}; DETACH DATABASE bk"
                ))
                .map_err(be)?;
            crate::store::encrypt::check_opens(&partial, key)?;
            before_place(&partial);
            // a hard link fails when the target exists, where a rename would silently replace a file that appeared
            // after the check above
            std::fs::hard_link(&partial, out).map_err(|e| {
                if e.kind() == std::io::ErrorKind::AlreadyExists {
                    already_exists(out)
                } else {
                    Error::Backend(format!("putting the backup in place: {e}"))
                }
            })
        })();
        let _ = std::fs::remove_file(&partial);
        if result.is_err() {
            let _ = self.conn.execute_batch("DETACH DATABASE bk");
        }
        result
    }
}

fn already_exists(out: &Path) -> Error {
    Error::Invalid(format!(
        "{} already exists; a backup never overwrites a file",
        shown_path(out)
    ))
}

/// Create `path` empty with mode 0600, failing when it exists.
fn create_private(path: &Path) -> Result<()> {
    create_private_file(path).map_err(|e| Error::Backend(format!("creating the backup file: {e}")))
}

/// Create `path` empty, new, and 0600 before SQLite sees it: SQLite would create it with the umask mode (#2858). An
/// empty file is a fresh database to SQLite, so `ATTACH` on it works as on a missing name.
pub(crate) fn create_private_file(path: &Path) -> std::io::Result<()> {
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
    opts.open(path).map(|_| ())
}

//! The store generation (#2868): one counter inside the store that rises each time an administrative act is recorded
//! (a grant, a revocation, a verifier change, anything audited). A copy of the file from before such an act holds a
//! lower number than the one kept outside the store beside the key, which is how an older copy is told from the
//! current one. A store with no row reads as 0.
use super::{SqliteStore, be};
use crate::domain::Result;
use crate::keys::Key;
use std::path::Path;
use std::time::Duration;

impl SqliteStore {
    /// The generation of this store, 0 when none was ever recorded.
    pub fn generation(&self) -> Result<u64> {
        let n: Option<i64> =
            self.optional("SELECT gen FROM store_generation WHERE id=1", [], |r| {
                r.get(0)
            })?;
        Ok(n.map_or(0, |n| n.max(0) as u64))
    }

    /// Raise the generation by one and return the new value.
    pub fn bump_generation(&self) -> Result<u64> {
        self.immediate(|| {
            self.exec(
                "INSERT INTO store_generation(id,gen) VALUES(1,1) ON CONFLICT(id) DO UPDATE SET gen=gen+1",
                [],
            )?;
            self.generation_raised.set(true);
            self.generation()
        })
    }

    /// Have `hook` called with the generation after each outermost commit that raised it (#2977). The first hook set
    /// stays.
    pub(crate) fn on_generation_commit(&self, hook: impl Fn(u64) + Send + 'static) {
        let _ = self.after_generation.set(Box::new(hook));
    }

    /// After a COMMIT: pass the committed generation to the hook when this transaction raised it. The number is read
    /// back from the store, so one that was rolled back is never passed on. A failed read is only said: the commit
    /// stands.
    pub(super) fn tell_generation(&self) {
        if !self.generation_raised.replace(false) {
            return;
        }
        let Some(hook) = self.after_generation.get() else {
            return;
        };
        match self.generation() {
            Ok(n) => hook(n),
            Err(e) => eprintln!(
                "klatch: warning: the change is recorded, but the count of administrative acts could not be read back ({})",
                crate::domain::shown(e.to_string())
            ),
        }
    }

    /// Set the generation to `to` when that is higher than the stored one (a store that was restored from an older
    /// copy, accepted on purpose, is brought level with the counter kept outside it).
    pub fn raise_generation_to(&self, to: u64) -> Result<()> {
        self.immediate(|| {
            self.exec(
                "INSERT INTO store_generation(id,gen) VALUES(1,?1) ON CONFLICT(id) DO UPDATE SET gen=MAX(gen,?1)",
                [to as i64],
            )
            .map(|_| ())
        })
    }

    /// The generation of the store at `path`, read-only (for `klatch doctor`); 0 for a store with no such table.
    pub fn read_generation(path: &Path, key: &Key) -> Result<u64> {
        let conn = Self::open_probe(path)?;
        conn.busy_timeout(Duration::from_millis(1000)).map_err(be)?;
        Self::unlock(&conn, key)?;
        let has: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='store_generation'",
                [],
                |r| r.get(0),
            )
            .map_err(be)?;
        if has == 0 {
            return Ok(0);
        }
        let n: Option<i64> = conn
            .query_row("SELECT gen FROM store_generation WHERE id=1", [], |r| {
                r.get(0)
            })
            .map(Some)
            .or_else(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => Ok(None),
                e => Err(be(e)),
            })?;
        Ok(n.map_or(0, |n| n.max(0) as u64))
    }
}

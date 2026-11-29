//! The end-of-scenario examination of a world's store (#621).

use super::World;
use klatch::keys::{FileKeys, KeySource, store_key_name};

impl World {
    /// Examine this world's store without changing it (#621): SQLite's page check, a gapless `seq` in every room, and
    /// an archive entry behind every tombstone. `Ok` also when the scenario never made a store.
    pub fn check_integrity(&self) -> Result<(), String> {
        if self.damaged.get() || !self.has_store() {
            return Ok(());
        }
        let key = self.store_key()?;
        let problems = klatch::store::check_store(&self.home.join("rooms.db"), &key)
            .map_err(|e| format!("integrity: the store could not be examined: {e}"))?;
        problems_to_result(&problems)
    }

    /// The key that opens this world's store, or why there is none.
    fn store_key(&self) -> Result<klatch::keys::Key, String> {
        FileKeys::new(&self.key_dir())
            .get(&store_key_name(&self.home))
            .map_err(|e| format!("integrity: reading the store key: {e}"))?
            .ok_or_else(|| "integrity: the world has a store but no key to open it".to_string())
    }
}

/// No problems is a pass; any problems are one error naming them all.
fn problems_to_result(problems: &[String]) -> Result<(), String> {
    if problems.is_empty() {
        Ok(())
    } else {
        Err(format!("integrity: {}", problems.join("; ")))
    }
}

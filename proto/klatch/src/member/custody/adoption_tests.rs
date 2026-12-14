//! Plaintext adoption consent is enforced under the directory lock, and a missing store whose key exists is not
//! silently re-made (#2856, R4 and R5 of the 2026-12-14 review). Temporary homes only; none sets an environment
//! variable, so none can consent to a conversion.

use super::*;
use crate::keys::FileKeys;

const NAME: &str = "store-test";

/// A key source whose first `get` runs `swap`: the instant between the consent check and the conversion, since the
/// consent check of an encrypted file reads no key and the open reads it next.
struct Swapping {
    inner: FileKeys,
    swap: Box<dyn Fn() + Send + Sync>,
    done: std::sync::atomic::AtomicBool,
}

impl KeySource for Swapping {
    fn get(&self, name: &str) -> Result<Option<Key>, crate::keys::Error> {
        let found = self.inner.get(name)?;
        if !self.done.swap(true, std::sync::atomic::Ordering::SeqCst) {
            (self.swap)();
        }
        Ok(found)
    }
    fn put(&self, name: &str, key: &Key) -> Result<(), crate::keys::Error> {
        self.inner.put(name, key)
    }
    fn delete(&self, name: &str) -> Result<(), crate::keys::Error> {
        self.inner.delete(name)
    }
    fn describe(&self) -> &'static str {
        "file"
    }
}

fn plain_file(path: &Path) {
    let c = rusqlite::Connection::open(path).unwrap();
    c.execute_batch("CREATE TABLE forged(a INTEGER); INSERT INTO forged VALUES (1);")
        .unwrap();
}

fn file_home(d: &Path) -> KeyHome {
    KeyHome {
        source: Box::new(FileKeys::new(&d.join("keys"))),
        name: NAME.into(),
        warning: None,
    }
}

#[test]
fn a_plaintext_file_swapped_in_after_the_consent_check_is_refused_and_left_alone() {
    let d = crate::store::test_dir::TestDir::new("adopt-swap");
    let db = d.join("klatch.db");
    drop(open_store_in(&db, &file_home(&d)).unwrap());
    let planted = {
        let (db, d) = (db.clone(), d.join("planted.db"));
        move || {
            plain_file(&d);
            std::fs::rename(&d, &db).unwrap();
        }
    };
    let kh = KeyHome {
        source: Box::new(Swapping {
            inner: FileKeys::new(&d.join("keys")),
            swap: Box::new(planted),
            done: false.into(),
        }),
        name: NAME.into(),
        warning: None,
    };
    let err = open_store_in(&db, &kh).err().map(|e| e.to_string());
    assert!(
        err.as_deref().is_some_and(|e| e.contains(MIGRATE_ENV)),
        "the swapped file must be refused: {err:?}"
    );
    assert!(is_plaintext(&db), "the planted file was converted");
    let backups = std::fs::read_dir(&*d)
        .unwrap()
        .filter(|e| {
            e.as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .contains("plaintext-backup")
        })
        .count();
    assert_eq!(backups, 0, "a refusal makes no backup");
}

#[test]
fn a_missing_store_with_an_existing_key_is_not_made_again_silently() {
    let d = crate::store::test_dir::TestDir::new("adopt-missing");
    let db = d.join("klatch.db");
    drop(open_store_in(&db, &file_home(&d)).unwrap());
    std::fs::remove_file(&db).unwrap();
    let err = open_store_in(&db, &file_home(&d))
        .err()
        .map(|e| e.to_string());
    assert!(
        err.as_deref()
            .is_some_and(|e| e.contains("klatch doctor") && e.contains(RECREATE_ENV)),
        "{err:?}"
    );
    assert!(!db.exists(), "nothing was made");
}

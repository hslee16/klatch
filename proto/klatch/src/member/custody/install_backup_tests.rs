//! A backup and its key installed together where there is no store and no key (#2367). The store and the key must
//! appear as one: at no instant is there an unreadable store, and a crash never leaves a key for a store that is not
//! there.

use super::*;
use crate::keys::{FileKeys, KeySource};
use crate::store::areas::*;
use crate::store::{Seat, SqliteStore, insecure_test_key as stored_with};
use std::sync::{Arc, Mutex};

fn scratch(tag: &str) -> crate::store::test_dir::TestDir {
    crate::store::test_dir::TestDir::new(&format!("install-backup-{tag}"))
}

/// Fails the first `put` of the name ending as given, after which it behaves.
struct FailsPutOf {
    inner: FileKeys,
    ending: &'static str,
    tripped: std::sync::atomic::AtomicBool,
}

impl KeySource for FailsPutOf {
    fn get(&self, name: &str) -> Result<Option<Key>, crate::keys::Error> {
        self.inner.get(name)
    }
    fn put(&self, name: &str, key: &Key) -> Result<(), crate::keys::Error> {
        let name_is_it = if self.ending.is_empty() {
            !name.ends_with("-next")
        } else {
            name.ends_with(self.ending)
        };
        if name_is_it && !self.tripped.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return Err(crate::keys::Error::Store("the key store went away".into()));
        }
        self.inner.put(name, key)
    }
    fn delete(&self, name: &str) -> Result<(), crate::keys::Error> {
        self.inner.delete(name)
    }
    fn describe(&self) -> &'static str {
        "file"
    }
}

struct Fixture {
    dir: crate::store::test_dir::TestDir,
    backup: PathBuf,
}

/// A backup file of a store with one message, made under the test key.
fn fixture(tag: &str) -> Fixture {
    let dir = scratch(tag);
    let old = dir.join("old.db");
    let backup = dir.join("backup.db");
    let s = SqliteStore::open(&old, &stored_with()).unwrap();
    s.join("r", "alice", 1).unwrap();
    s.post(Seat::new("r", "alice"), "kept", 2).unwrap();
    s.backup_to(&backup, &stored_with()).unwrap();
    Fixture { dir, backup }
}

fn home(dir: &Path, source: Box<dyn KeySource>) -> KeyHome {
    let _ = dir;
    KeyHome {
        source,
        name: "store-test".into(),
        warning: None,
    }
}

fn file_home(dir: &Path) -> KeyHome {
    home(dir, Box::new(FileKeys::new(&dir.join("keys"))))
}

fn bodies(db: &Path) -> Vec<String> {
    SqliteStore::open(db, &stored_with())
        .unwrap()
        .tail("r", 0, 10)
        .unwrap()
        .into_iter()
        .map(|m| m.body)
        .collect()
}

#[test]
fn the_store_and_the_key_come_together_and_no_second_key_is_left() {
    let f = fixture("whole");
    let db = f.dir.join("new").join("rooms.db");
    let kh = file_home(&f.dir.join("new"));
    install_backup_and_key_in(&db, &kh, &f.backup, &stored_with()).unwrap();
    assert_eq!(bodies(&db), ["kept"]);
    assert_eq!(kh.source.get(&kh.name).unwrap(), Some(stored_with()));
    assert_eq!(kh.source.get(&next_name(&kh.name)).unwrap(), None);
    // the ordinary open finds the key and the store
    open_store_in(&db, &kh).unwrap();
    assert!(!f.dir.join("new").join("rooms.db.restoring").exists());
}

#[test]
fn before_the_swap_the_store_is_not_there_and_no_main_key_is() {
    let f = fixture("before");
    let db = f.dir.join("rooms.db");
    let kh = Arc::new(file_home(&f.dir.to_path_buf()));
    let seen = Arc::new(Mutex::new(None));
    {
        let (db, kh, seen) = (db.clone(), kh.clone(), seen.clone());
        crate::store::encrypt::before_swap::set(move || {
            *seen.lock().unwrap() = Some((
                db.exists(),
                kh.source.get(&kh.name).unwrap().is_some(),
                kh.source.get(&next_name(&kh.name)).unwrap().is_some(),
            ));
        });
    }
    install_backup_and_key_in(&db, &kh, &f.backup, &stored_with()).unwrap();
    // no store, no main key; the key is waiting under its second name for the store that is about to come
    assert_eq!(*seen.lock().unwrap(), Some((false, false, true)));
}

#[test]
fn a_death_between_the_swap_and_the_key_leaves_a_store_that_the_next_open_makes_whole() {
    let f = fixture("after");
    let db = f.dir.join("rooms.db");
    let died = FailsPutOf {
        inner: FileKeys::new(&f.dir.join("keys")),
        ending: "",
        tripped: false.into(),
    };
    let r = install_backup_and_key_in(
        &db,
        &home(&f.dir, Box::new(died)),
        &f.backup,
        &stored_with(),
    );
    assert!(r.is_err());
    // the store is there and holds the backup; only the second name holds its key
    assert_eq!(bodies(&db), ["kept"]);
    let kh = file_home(&f.dir.to_path_buf());
    assert_eq!(kh.source.get(&kh.name).unwrap(), None);
    assert!(kh.source.get(&next_name(&kh.name)).unwrap().is_some());
    // an ordinary open does not make a new key, and does not call the store lost: it finishes the install
    let s = open_store_in(&db, &kh).unwrap();
    drop(s);
    assert_eq!(kh.source.get(&kh.name).unwrap(), Some(stored_with()));
    assert_eq!(kh.source.get(&next_name(&kh.name)).unwrap(), None);
    assert_eq!(bodies(&db), ["kept"]);
}

#[test]
fn a_key_that_cannot_be_stored_leaves_nothing_at_all() {
    let f = fixture("nokey");
    let db = f.dir.join("rooms.db");
    let refused = FailsPutOf {
        inner: FileKeys::new(&f.dir.join("keys")),
        ending: "-next",
        tripped: false.into(),
    };
    let r = install_backup_and_key_in(
        &db,
        &home(&f.dir, Box::new(refused)),
        &f.backup,
        &stored_with(),
    );
    assert!(r.is_err());
    assert!(!db.exists(), "a store came without its key");
    assert!(!db.with_extension("db.restoring").exists());
    let kh = file_home(&f.dir.to_path_buf());
    assert_eq!(kh.source.get(&kh.name).unwrap(), None);
    assert_eq!(kh.source.get(&next_name(&kh.name)).unwrap(), None);
}

#[test]
fn a_backup_that_does_not_open_with_the_key_leaves_nothing_at_all() {
    let f = fixture("wrongkey");
    let db = f.dir.join("rooms.db");
    let kh = file_home(&f.dir.to_path_buf());
    let other = crate::keys::Key::from_bytes([0x11; 32]);
    assert!(install_backup_and_key_in(&db, &kh, &f.backup, &other).is_err());
    assert!(!db.exists());
    assert_eq!(kh.source.get(&kh.name).unwrap(), None);
    assert_eq!(kh.source.get(&next_name(&kh.name)).unwrap(), None);
}

#[test]
fn it_never_replaces_a_store_or_a_key() {
    // a store
    let f = fixture("store");
    let db = f.dir.join("rooms.db");
    std::fs::write(&db, b"not yours to replace").unwrap();
    let kh = file_home(&f.dir.to_path_buf());
    assert!(install_backup_and_key_in(&db, &kh, &f.backup, &stored_with()).is_err());
    assert_eq!(std::fs::read(&db).unwrap(), b"not yours to replace");
    assert_eq!(kh.source.get(&kh.name).unwrap(), None);
    assert_eq!(kh.source.get(&next_name(&kh.name)).unwrap(), None);
    // a key
    let g = fixture("key");
    let db = g.dir.join("rooms.db");
    let kh = file_home(&g.dir.to_path_buf());
    let present = crate::keys::Key::from_bytes([0x22; 32]);
    kh.source.put(&kh.name, &present).unwrap();
    assert!(install_backup_and_key_in(&db, &kh, &g.backup, &stored_with()).is_err());
    assert!(!db.exists());
    assert_eq!(kh.source.get(&kh.name).unwrap(), Some(present));
    // a log of a store that is gone
    let h = fixture("log");
    let db = h.dir.join("rooms.db");
    std::fs::write(h.dir.join("rooms.db-wal"), b"x").unwrap();
    let kh = file_home(&h.dir.to_path_buf());
    assert!(install_backup_and_key_in(&db, &kh, &h.backup, &stored_with()).is_err());
    assert!(!db.exists());
    assert_eq!(kh.source.get(&kh.name).unwrap(), None);
}

#[test]
fn the_empty_machine_is_no_key_and_nothing_at_the_store_path() {
    let f = fixture("empty");
    let db = f.dir.join("rooms.db");
    let kh = file_home(&f.dir.to_path_buf());
    assert!(is_empty_machine_in(&db, &kh));
    std::fs::write(&db, b"").unwrap();
    assert!(!is_empty_machine_in(&db, &kh));
    std::fs::remove_file(&db).unwrap();
    kh.source.put(&kh.name, &stored_with()).unwrap();
    assert!(!is_empty_machine_in(&db, &kh));
}

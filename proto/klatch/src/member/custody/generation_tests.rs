//! An older copy of the store under the same key is refused (#2868). Temporary homes only; none sets an environment
//! variable, so the override is tested through `open_store_accepting`.

use super::*;
use crate::keys::FileKeys;
use crate::store::{NewAudit, PolicyStore};

const NAME: &str = "store-test";

fn home(d: &Path) -> KeyHome {
    KeyHome {
        source: Box::new(FileKeys::new(&d.join("keys"))),
        name: NAME.into(),
        warning: None,
    }
}

fn act(db: &Path, d: &Path) {
    let s = open_store_in(db, &home(d)).unwrap();
    let entry = NewAudit {
        action: "revoke",
        target: "bob",
        detail: "",
    };
    s.record_audit(&entry, 10).unwrap();
}

/// Save the store file as it is now, and put that copy back over the store later.
fn snapshot(db: &Path, to: &Path) {
    std::fs::copy(db, to).unwrap();
}

fn restore(db: &Path, from: &Path) {
    for ext in ["-wal", "-shm"] {
        let mut side = db.as_os_str().to_owned();
        side.push(ext);
        let _ = std::fs::remove_file(side);
    }
    std::fs::copy(from, db).unwrap();
}

#[test]
fn a_store_that_only_moves_forward_opens_every_time() {
    let d = crate::store::test_dir::TestDir::new("gen-forward");
    let db = d.join("klatch.db");
    act(&db, &d);
    act(&db, &d);
    let s = open_store_in(&db, &home(&d)).unwrap();
    assert_eq!(s.generation().unwrap(), 2);
    assert_eq!(
        outside_generation(&home(&d)),
        Some(2),
        "kept beside the key"
    );
}

#[test]
fn an_older_copy_of_the_store_is_refused_and_left_alone() {
    let d = crate::store::test_dir::TestDir::new("gen-rollback");
    let db = d.join("klatch.db");
    let old = d.join("older.db");
    act(&db, &d);
    snapshot(&db, &old);
    act(&db, &d);
    drop(open_store_in(&db, &home(&d)).unwrap());
    restore(&db, &old);
    let err = open_store_in(&db, &home(&d)).err().map(|e| e.to_string());
    assert!(
        err.as_deref()
            .is_some_and(|e| e.contains("older") && e.contains(ACCEPT_ROLLBACK_ENV)),
        "{err:?}"
    );
    assert_eq!(
        outside_generation(&home(&d)),
        Some(2),
        "the counter did not fall"
    );
}

/// The number is written as the act commits (#2977), so a copy from before the last act is refused with no open
/// between.
#[test]
fn an_older_copy_put_back_before_the_next_open_is_refused() {
    let d = crate::store::test_dir::TestDir::new("gen-before-open");
    let db = d.join("klatch.db");
    let old = d.join("older.db");
    act(&db, &d);
    snapshot(&db, &old);
    act(&db, &d);
    assert_eq!(outside_generation(&home(&d)), Some(2), "kept at the act");
    restore(&db, &old);
    assert!(open_store_in(&db, &home(&d)).is_err());
}

fn revoke(s: &SqliteStore) -> crate::domain::Result<()> {
    let entry = NewAudit {
        action: "revoke",
        target: "bob",
        detail: "",
    };
    s.record_audit(&entry, 10)
}

#[test]
fn nested_acts_are_kept_once_the_outermost_transaction_commits() {
    let d = crate::store::test_dir::TestDir::new("gen-nested");
    let db = d.join("klatch.db");
    let s = open_store_in(&db, &home(&d)).unwrap();
    s.atomically(&mut || {
        revoke(&s)?;
        s.atomically(&mut || revoke(&s))?;
        assert_eq!(outside_generation(&home(&d)), None, "not committed yet");
        Ok(())
    })
    .unwrap();
    assert_eq!(outside_generation(&home(&d)), Some(2));
}

#[test]
fn an_act_that_is_rolled_back_is_not_kept() {
    let d = crate::store::test_dir::TestDir::new("gen-undone");
    let db = d.join("klatch.db");
    let s = open_store_in(&db, &home(&d)).unwrap();
    let undone = s.atomically(&mut || {
        revoke(&s)?;
        Err(crate::domain::Error::Backend("no".into()))
    });
    assert!(undone.is_err());
    s.atomically(&mut || Ok(())).unwrap();
    assert_eq!(outside_generation(&home(&d)), None);
    revoke(&s).unwrap();
    assert_eq!(outside_generation(&home(&d)), Some(1));
}

#[test]
fn an_act_never_lowers_the_kept_number() {
    let d = crate::store::test_dir::TestDir::new("gen-act-lower");
    let db = d.join("klatch.db");
    let s = open_store_in(&db, &home(&d)).unwrap();
    keep_outside_generation(&home(&d), 9);
    revoke(&s).unwrap();
    assert_eq!(outside_generation(&home(&d)), Some(9));
}

/// A directory in the file's place cannot be read or replaced, also by root.
#[test]
fn a_number_that_cannot_be_kept_is_said_and_does_not_fail_the_act() {
    let d = crate::store::test_dir::TestDir::new("gen-unwritable");
    let db = d.join("klatch.db");
    let s = open_store_in(&db, &home(&d)).unwrap();
    let file = d.join("keys").join(format!("{NAME}.gen"));
    std::fs::create_dir_all(&file).unwrap();
    revoke(&s).unwrap();
    assert_eq!(s.audit_log(10).unwrap().len(), 1);
    let said = keep_or_warning(&file, 1).unwrap_or_default();
    assert!(
        said.contains("is recorded") && said.contains("older copy"),
        "{said:?}"
    );
    assert!(open_store_in(&db, &home(&d)).is_ok());
}

#[test]
fn an_older_copy_is_taken_on_purpose_and_brought_level() {
    let d = crate::store::test_dir::TestDir::new("gen-accept");
    let db = d.join("klatch.db");
    let old = d.join("older.db");
    act(&db, &d);
    snapshot(&db, &old);
    act(&db, &d);
    drop(open_store_in(&db, &home(&d)).unwrap());
    restore(&db, &old);
    let s = open_store_accepting(&db, &home(&d), true).unwrap();
    assert_eq!(
        s.generation().unwrap(),
        2,
        "raised to the counter, never lowered"
    );
}

#[test]
fn a_store_that_never_recorded_an_act_opens_with_no_counter_kept() {
    let d = crate::store::test_dir::TestDir::new("gen-none");
    let db = d.join("klatch.db");
    drop(open_store_in(&db, &home(&d)).unwrap());
    assert_eq!(outside_generation(&home(&d)), None);
    drop(open_store_in(&db, &home(&d)).unwrap());
}

#[test]
fn the_count_is_a_gen_file_so_the_key_directory_still_holds_one_key() {
    let d = crate::store::test_dir::TestDir::new("gen-file");
    let db = d.join("klatch.db");
    act(&db, &d);
    drop(open_store_in(&db, &home(&d)).unwrap());
    let mut names: Vec<String> = std::fs::read_dir(d.join("keys"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, [format!("{NAME}.gen"), format!("{NAME}.key")]);
}

#[test]
fn forgetting_the_count_lets_a_restored_older_store_open() {
    let d = crate::store::test_dir::TestDir::new("gen-forget");
    let db = d.join("klatch.db");
    let old = d.join("older.db");
    act(&db, &d);
    snapshot(&db, &old);
    act(&db, &d);
    drop(open_store_in(&db, &home(&d)).unwrap());
    restore(&db, &old);
    forget_generation_file(&home(&d), &std::fs::File::open(&*d).unwrap());
    assert!(open_store_in(&db, &home(&d)).is_ok());
}

/// Key files whose first look for the count directory first lets another process record an act and open the store, so
/// the two numbers the check compares are looked at with that commit in between (#2934).
struct ActDuringCheck {
    keys: FileKeys,
    dir: std::path::PathBuf,
    done: std::cell::Cell<bool>,
}

impl KeySource for ActDuringCheck {
    fn get(&self, name: &str) -> Result<Option<Key>, crate::keys::Error> {
        self.keys.get(name)
    }
    fn put(&self, name: &str, key: &Key) -> Result<(), crate::keys::Error> {
        self.keys.put(name, key)
    }
    fn delete(&self, name: &str) -> Result<(), crate::keys::Error> {
        self.keys.delete(name)
    }
    fn describe(&self) -> &'static str {
        self.keys.describe()
    }
    fn counter_dir(&self) -> Option<&Path> {
        if !self.done.replace(true) {
            let db = self.dir.join("klatch.db");
            act(&db, &self.dir);
            drop(open_store_in(&db, &home(&self.dir)).unwrap());
        }
        self.keys.counter_dir()
    }
}

#[test]
fn an_act_recorded_by_another_process_during_the_check_is_not_taken_for_an_older_copy() {
    let d = crate::store::test_dir::TestDir::new("gen-race");
    let db = d.join("klatch.db");
    drop(open_store_in(&db, &home(&d)).unwrap());
    let racing = KeyHome {
        source: Box::new(ActDuringCheck {
            keys: FileKeys::new(&d.join("keys")),
            dir: d.to_path_buf(),
            done: Default::default(),
        }),
        name: NAME.into(),
        warning: None,
    };
    let opened = open_store_in(&db, &racing)
        .map(|_| ())
        .map_err(|e| e.to_string());
    assert_eq!(opened, Ok(()));
    assert_eq!(outside_generation(&home(&d)), Some(1));
}

/// Key files whose second look for the count directory (the one made to write the number) first lets another process
/// record an act and keep a higher number, so the writer is left holding a stale one (#2937).
struct ActBeforeWrite {
    keys: FileKeys,
    dir: std::path::PathBuf,
    looks: std::cell::Cell<u32>,
}

impl KeySource for ActBeforeWrite {
    fn get(&self, name: &str) -> Result<Option<Key>, crate::keys::Error> {
        self.keys.get(name)
    }
    fn put(&self, name: &str, key: &Key) -> Result<(), crate::keys::Error> {
        self.keys.put(name, key)
    }
    fn delete(&self, name: &str) -> Result<(), crate::keys::Error> {
        self.keys.delete(name)
    }
    fn describe(&self) -> &'static str {
        self.keys.describe()
    }
    fn counter_dir(&self) -> Option<&Path> {
        self.looks.set(self.looks.get() + 1);
        if self.looks.get() == 2 {
            let db = self.dir.join("klatch.db");
            act(&db, &self.dir);
            drop(open_store_in(&db, &home(&self.dir)).unwrap());
        }
        self.keys.counter_dir()
    }
}

#[test]
fn a_late_writer_with_a_lower_number_does_not_move_the_kept_number_down() {
    let d = crate::store::test_dir::TestDir::new("gen-late");
    let db = d.join("klatch.db");
    act(&db, &d);
    std::fs::remove_file(d.join("keys").join(format!("{NAME}.gen"))).unwrap();
    let late = KeyHome {
        source: Box::new(ActBeforeWrite {
            keys: FileKeys::new(&d.join("keys")),
            dir: d.to_path_buf(),
            looks: Default::default(),
        }),
        name: NAME.into(),
        warning: None,
    };
    drop(open_store_in(&db, &late).unwrap());
    assert_eq!(outside_generation(&home(&d)), Some(2));
}

/// Another writer is between its read and its replace: it holds the lock on the key directory.
#[test]
fn a_writer_waits_for_the_one_already_comparing_and_then_keeps_the_higher_number() {
    let d = crate::store::test_dir::TestDir::new("gen-lock");
    let keys = d.join("keys");
    std::fs::create_dir_all(&keys).unwrap();
    let held = std::fs::File::open(&keys).unwrap();
    held.lock().unwrap();
    let (done, finished) = std::sync::mpsc::channel();
    let dir = d.to_path_buf();
    let writer = std::thread::spawn(move || {
        keep_outside_generation(&home(&dir), 1);
        done.send(()).unwrap();
    });
    let early = finished.recv_timeout(std::time::Duration::from_millis(300));
    std::fs::write(keys.join(format!("{NAME}.gen")), "2").unwrap();
    drop(held);
    writer.join().unwrap();
    assert!(
        early.is_err(),
        "it wrote while another writer held the lock"
    );
    assert_eq!(outside_generation(&home(&d)), Some(2));
}

#[test]
fn a_kept_number_that_is_not_a_number_is_replaced() {
    let d = crate::store::test_dir::TestDir::new("gen-garbage");
    let keys = d.join("keys");
    std::fs::create_dir_all(&keys).unwrap();
    std::fs::write(keys.join(format!("{NAME}.gen")), [0xff, 0xfe]).unwrap();
    keep_outside_generation(&home(&d), 3);
    assert_eq!(outside_generation(&home(&d)), Some(3));
}

/// Key files that note, each time the count directory is looked for (the look made to forget the number), whether
/// the store directory is locked then (#2961).
struct LockProbe {
    keys: FileKeys,
    store_dir: std::path::PathBuf,
    locked: std::rc::Rc<std::cell::RefCell<Vec<bool>>>,
}

impl KeySource for LockProbe {
    fn get(&self, name: &str) -> Result<Option<Key>, crate::keys::Error> {
        self.keys.get(name)
    }
    fn put(&self, name: &str, key: &Key) -> Result<(), crate::keys::Error> {
        self.keys.put(name, key)
    }
    fn delete(&self, name: &str) -> Result<(), crate::keys::Error> {
        self.keys.delete(name)
    }
    fn describe(&self) -> &'static str {
        self.keys.describe()
    }
    fn counter_dir(&self) -> Option<&Path> {
        let dir = std::fs::File::open(&self.store_dir).unwrap();
        self.locked
            .borrow_mut()
            .push(dir.try_lock_shared().is_err());
        self.keys.counter_dir()
    }
}

fn probe(d: &Path) -> (KeyHome, std::rc::Rc<std::cell::RefCell<Vec<bool>>>) {
    let locked = std::rc::Rc::default();
    let source = LockProbe {
        keys: FileKeys::new(&d.join("keys")),
        store_dir: d.to_path_buf(),
        locked: std::rc::Rc::clone(&locked),
    };
    let home = KeyHome {
        source: Box::new(source),
        name: NAME.into(),
        warning: None,
    };
    (home, locked)
}

/// A store with two recorded acts and number 2 kept in `keys`, and a backup of it from after the first.
fn backed_up(
    d: &Path,
    keys: &dyn Fn() -> KeyHome,
) -> (std::path::PathBuf, std::path::PathBuf, Key) {
    let db = d.join("klatch.db");
    let backup = d.join("backup.db");
    let open = || open_store_in(&db, &keys()).unwrap();
    let entry = NewAudit {
        action: "revoke",
        target: "bob",
        detail: "",
    };
    open().record_audit(&entry, 10).unwrap();
    let key = keys().source.get(NAME).unwrap().unwrap();
    open().backup_to(&backup, &key).unwrap();
    open().record_audit(&entry, 11).unwrap();
    drop(open());
    assert_eq!(outside_generation(&keys()), Some(2));
    (db, backup, key)
}

/// An opener after the swap waits for the directory lock, so it must find the number gone when it gets it (#2961).
#[test]
fn a_restore_forgets_the_number_while_it_still_holds_the_store_directory() {
    let d = crate::store::test_dir::TestDir::new("gen-restore-lock");
    let (db, backup, key) = backed_up(&d, &|| home(&d));
    let (kh, locked) = probe(&d);
    restore_backup_in(&db, &kh, &backup, &key).unwrap();
    assert_eq!(
        *locked.borrow(),
        [true],
        "forgotten after the lock was let go"
    );
    assert_eq!(outside_generation(&home(&d)), None);
    let s = open_store_in(&db, &home(&d)).unwrap();
    assert_eq!(s.generation().unwrap(), 1);
}

/// Until the backup has the store's name the old store is there, and keeps its protection: a restore that dies
/// before the swap, or whose swap fails, forgets nothing.
#[test]
fn a_restore_forgets_nothing_before_the_swap_or_when_the_swap_fails() {
    let d = crate::store::test_dir::TestDir::new("gen-restore-fails");
    let (db, backup, key) = backed_up(&d, &|| home(&d));
    let (dir, restoring) = (d.to_path_buf(), d.join("klatch.db.restoring"));
    crate::store::encrypt::before_swap::set(move || {
        assert_eq!(outside_generation(&home(&dir)), Some(2), "forgotten early");
        std::fs::remove_file(&restoring).unwrap();
    });
    let said = restore_backup_in(&db, &home(&d), &backup, &key);
    crate::store::encrypt::before_swap::set(|| {});
    assert!(said.is_err(), "the swap did not fail");
    assert_eq!(outside_generation(&home(&d)), Some(2));
}

/// `KLATCH_KEY_DIR` may name the store's own directory: the lock already held there is not taken a second time.
#[test]
fn a_restore_with_the_keys_beside_the_store_does_not_wait_for_itself() {
    let d = crate::store::test_dir::TestDir::new("gen-restore-same-dir");
    let dir = d.to_path_buf();
    let (done, finished) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        let beside = || KeyHome {
            source: Box::new(FileKeys::new(&dir)),
            name: NAME.into(),
            warning: None,
        };
        let (db, backup, key) = backed_up(&dir, &beside);
        restore_backup_in(&db, &beside(), &backup, &key).unwrap();
        done.send(outside_generation(&beside())).unwrap();
    });
    let kept = finished.recv_timeout(std::time::Duration::from_secs(60));
    assert_eq!(kept, Ok(None), "the restore did not finish");
    worker.join().unwrap();
}

/// The same on an empty machine, where a number may be left from an earlier store of this name.
#[test]
fn a_restore_onto_nothing_forgets_a_left_over_number_under_the_lock() {
    let d = crate::store::test_dir::TestDir::new("gen-restore-nothing");
    let (db, backup, key) = backed_up(&d, &|| home(&d));
    for gone in ["klatch.db", "klatch.db-wal", "klatch.db-shm"] {
        let _ = std::fs::remove_file(d.join(gone));
    }
    home(&d).source.delete(NAME).unwrap();
    let (kh, locked) = probe(&d);
    install_backup_and_key_in(&db, &kh, &backup, &key).unwrap();
    assert_eq!(
        *locked.borrow(),
        [true],
        "forgotten after the lock was let go"
    );
    assert_eq!(outside_generation(&home(&d)), None);
    assert!(open_store_in(&db, &home(&d)).is_ok());
}

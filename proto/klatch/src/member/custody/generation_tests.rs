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
    forget_generation_file(&home(&d));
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
    assert_eq!(outside_generation(&home(&d)), None);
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

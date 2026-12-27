use super::*;
use std::sync::{Arc, Condvar, Mutex};

type Gate = Arc<(Mutex<(bool, bool)>, Condvar)>; // (started, released)

fn signal_and_wait(state: &Gate) {
    let (m, cv) = &**state;
    let mut g = m.lock().unwrap();
    g.0 = true;
    cv.notify_all();
    let _ = cv
        .wait_timeout_while(g, std::time::Duration::from_secs(20), |g| !g.1)
        .unwrap();
}

/// Bounded: when the other thread fails before it gets to the gate (a broken key source, #2918), the test
/// fails instead of waiting for ever.
fn wait_started(state: &Gate) {
    let (m, cv) = &**state;
    let (g, waited) = cv
        .wait_timeout_while(m.lock().unwrap(), std::time::Duration::from_secs(30), |g| {
            !g.0
        })
        .unwrap();
    let timed_out = waited.timed_out();
    drop(g);
    assert!(!timed_out, "the other thread never reached the gate");
}

fn release(state: &Gate) {
    let (m, cv) = &**state;
    m.lock().unwrap().1 = true;
    cv.notify_all();
}

/// A file key source whose first `get` reports what it found and then stalls until told to go: the moment in
/// #596 when one process has looked and found no key while another makes the key and the store.
struct Stalled {
    inner: crate::keys::FileKeys,
    state: Gate, // (first get done, released)
    first: std::sync::atomic::AtomicBool,
}

impl KeySource for Stalled {
    fn get(&self, name: &str) -> Result<Option<Key>, crate::keys::Error> {
        let found = self.inner.get(name)?;
        if !self.first.swap(true, std::sync::atomic::Ordering::SeqCst) {
            signal_and_wait(&self.state);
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

fn home(source: Box<dyn KeySource>) -> KeyHome {
    KeyHome {
        source,
        name: "store-test".into(),
        warning: None,
    }
}

fn scratch(tag: &str) -> crate::store::test_dir::TestDir {
    crate::store::test_dir::TestDir::new(&format!("custody-{tag}"))
}

#[test]
fn a_process_that_looked_before_the_key_was_made_still_opens_the_new_store() {
    let d = scratch("race");
    let db = d.join("klatch.db");
    let state = Arc::new((Mutex::new((false, false)), Condvar::new()));
    let late = {
        let (db, keys, state) = (db.clone(), d.join("keys"), state.clone());
        std::thread::spawn(move || {
            let src = Stalled {
                inner: crate::keys::FileKeys::new(&keys),
                state,
                first: false.into(),
            };
            open_store_in(&db, &home(Box::new(src))).map(|_| ())
        })
    };
    // wait until the late process has looked and found no key
    wait_started(&state);
    let keys = crate::keys::FileKeys::new(&d.join("keys"));
    open_store_in(&db, &home(Box::new(keys))).unwrap();
    release(&state);
    let r = late.join().unwrap();
    assert!(r.is_ok(), "{:?}", r.err());
}

#[test]
fn an_encrypted_store_without_a_key_still_says_how_to_recover() {
    let d = scratch("lost");
    let db = d.join("klatch.db");
    let keys = crate::keys::FileKeys::new(&d.join("keys"));
    open_store_in(&db, &home(Box::new(keys))).unwrap();
    std::fs::remove_dir_all(d.join("keys")).unwrap();
    let keys = crate::keys::FileKeys::new(&d.join("keys"));
    let err = open_store_in(&db, &home(Box::new(keys)))
        .err()
        .unwrap()
        .to_string();
    assert!(err.contains("admin recover"), "{err}");
}

fn file_home(d: &Path) -> KeyHome {
    home(Box::new(crate::keys::FileKeys::new(&d.join("keys"))))
}

/// A store in `d` with one archive file of an old message, made under the store's current key.
fn store_with_archive(d: &Path) -> PathBuf {
    let db = d.join("klatch.db");
    let kh = file_home(d);
    let store = open_store_in(&db, &kh).unwrap();
    let key = kh.source.get(&kh.name).unwrap().unwrap();
    crate::store::MessageStore::join(&store, "r", "alice", 1).unwrap();
    let seat = crate::store::Seat::new("r", "alice");
    crate::store::MessageStore::post(&store, seat, "old words", 10).unwrap();
    let dir = d.join("archive");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("r-100.db");
    store.archive_before("r", 500, &file, &key).unwrap();
    file
}

#[test]
fn rotating_the_key_moves_the_archives_to_the_new_key_so_they_still_restore() {
    let d = scratch("rot-archive");
    let file = store_with_archive(&d);
    let kh = file_home(&d);
    let new = rotate_key_in(&d.join("klatch.db"), &kh).unwrap();
    let listed = crate::store::list_archives(&d.join("archive"), &new).unwrap();
    assert!(
        matches!(listed[0].state, crate::store::ArchiveState::Ok { .. }),
        "{:?}",
        listed[0].state
    );
    let store = open_store_in(&d.join("klatch.db"), &kh).unwrap();
    assert_eq!(store.restore_archive(&file, &new).unwrap(), 1);
}

#[test]
fn rotating_with_an_archive_that_does_not_open_refuses_and_changes_nothing() {
    let d = scratch("rot-refuse");
    let file = store_with_archive(&d);
    std::fs::copy(&file, file.with_file_name("r-200.db")).unwrap();
    let strange = Key::generate().unwrap();
    let old = file_home(&d).source.get("store-test").unwrap().unwrap();
    crate::store::rekey_archives(&d.join("archive"), &old, &strange).unwrap();
    // both files are now under a third key: neither the current nor a new key opens them
    let kh = file_home(&d);
    let err = rotate_key_in(&d.join("klatch.db"), &kh)
        .err()
        .unwrap()
        .to_string();
    assert!(
        err.contains("r-100.db") && err.contains("not changed"),
        "{err}"
    );
    let still = kh.source.get("store-test").unwrap().unwrap();
    assert!(still == old, "the store key changed");
    assert!(kh.source.get("store-test-next").unwrap().is_none());
    assert!(open_store_in(&d.join("klatch.db"), &kh).is_ok());
}

/// A key source that, when the rotation stores its new key, says so and then waits to be released: the rotation
/// is then in the middle of its work, holding whatever it holds.
struct HoldRotation {
    inner: crate::keys::FileKeys,
    state: Gate, // (rotation started, released)
}

impl KeySource for HoldRotation {
    fn get(&self, name: &str) -> Result<Option<Key>, crate::keys::Error> {
        self.inner.get(name)
    }
    fn put(&self, name: &str, key: &Key) -> Result<(), crate::keys::Error> {
        self.inner.put(name, key)?;
        if name.ends_with("-next") {
            signal_and_wait(&self.state);
        }
        Ok(())
    }
    fn delete(&self, name: &str) -> Result<(), crate::keys::Error> {
        self.inner.delete(name)
    }
    fn describe(&self) -> &'static str {
        "file"
    }
}

/// Start a rotation that stops half way (new key stored, store not yet re-keyed). Returns the thread and the
/// switch that lets it go on.
fn rotation_held_half_way(d: &Path) -> (std::thread::JoinHandle<Result<Key>>, Gate) {
    let state = Arc::new((Mutex::new((false, false)), Condvar::new()));
    let t = {
        let (db, keys, state) = (d.join("klatch.db"), d.join("keys"), state.clone());
        std::thread::spawn(move || {
            let src = HoldRotation {
                inner: crate::keys::FileKeys::new(&keys),
                state,
            };
            rotate_key_in(&db, &home(Box::new(src)))
        })
    };
    wait_started(&state);
    (t, state)
}

#[test]
fn a_process_that_opens_during_a_rotation_waits_for_it_and_then_opens_with_the_new_key() {
    let d = scratch("rot-open");
    store_with_archive(&d);
    let (rotation, state) = rotation_held_half_way(&d);
    let (tx, rx) = std::sync::mpsc::channel();
    let opener = {
        let d = d.to_path_buf();
        std::thread::spawn(move || {
            let r = open_store_in(&d.join("klatch.db"), &file_home(&d)).map(|_| ());
            let _ = tx.send(());
            r
        })
    };
    // the opener must not get through while the rotation holds the store
    assert!(
        rx.recv_timeout(std::time::Duration::from_millis(400))
            .is_err(),
        "an opener got through in the middle of a rotation"
    );
    release(&state);
    let new = rotation.join().unwrap().unwrap();
    let r = opener.join().unwrap();
    assert!(r.is_ok(), "{:?}", r.err());
    let now = file_home(&d).source.get("store-test").unwrap().unwrap();
    assert!(now == new);
}

#[test]
fn an_archive_written_under_a_key_that_rotated_meanwhile_is_moved_to_the_current_key() {
    let d = scratch("rot-stale-archive");
    let first = store_with_archive(&d);
    let kh = file_home(&d);
    let used = kh.source.get("store-test").unwrap().unwrap();
    let current = rotate_key_in(&d.join("klatch.db"), &kh).unwrap();
    // an archiver that read the key before the rotation finishes its file after it
    let store = open_store_in(&d.join("klatch.db"), &kh).unwrap();
    crate::store::MessageStore::post(
        &store,
        crate::store::Seat::new("r", "alice"),
        "later old",
        20,
    )
    .unwrap();
    let late = d.join("archive").join("r-200.db");
    store.archive_before("r", 500, &late, &used).unwrap();
    settle_archive_keys(
        &d.join("klatch.db"),
        &kh,
        &used,
        std::slice::from_ref(&late),
    )
    .unwrap();
    let listed = crate::store::list_archives(&d.join("archive"), &current).unwrap();
    assert_eq!(listed.len(), 2);
    assert!(
        listed
            .iter()
            .all(|a| matches!(a.state, crate::store::ArchiveState::Ok { .. })),
        "{listed:?}"
    );
    let _ = first;
}

#[test]
fn a_second_rotation_waits_for_the_first_and_both_finish_with_a_store_that_opens() {
    let d = scratch("rot-two");
    store_with_archive(&d);
    let (first, state) = rotation_held_half_way(&d);
    let second = {
        let d = d.to_path_buf();
        std::thread::spawn(move || rotate_key_in(&d.join("klatch.db"), &file_home(&d)))
    };
    release(&state);
    first.join().unwrap().unwrap();
    let last = second.join().unwrap().unwrap();
    let kh = file_home(&d);
    let now = kh.source.get("store-test").unwrap().unwrap();
    assert!(now == last, "the stored key is not the last rotation's");
    assert!(kh.source.get("store-test-next").unwrap().is_none());
    assert!(open_store_in(&d.join("klatch.db"), &kh).is_ok());
}

#[test]
fn opens_do_not_wait_for_each_other() {
    // only a rotation needs the store alone; fifty workers starting at once queued behind one exclusive lock and
    // the median post went from 26 ms to 170 ms. Another opener's (shared) lock must not hold an open back.
    let d = scratch("open-shared");
    store_with_archive(&d);
    let other_opener = crate::store::encrypt::lock_dir_shared(&d.join("klatch.db")).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let opener = {
        let d = d.to_path_buf();
        std::thread::spawn(move || {
            let r = open_store_in(&d.join("klatch.db"), &file_home(&d)).map(|_| ());
            let _ = tx.send(());
            r
        })
    };
    let got_through = rx.recv_timeout(std::time::Duration::from_secs(5)).is_ok();
    drop(other_opener);
    assert!(opener.join().unwrap().is_ok());
    assert!(got_through, "an open waited for another open");
}

#[test]
fn a_process_that_read_the_old_key_before_a_rotation_still_opens_afterwards() {
    let d = scratch("rot-stale");
    store_with_archive(&d);
    let state = Arc::new((Mutex::new((false, false)), Condvar::new()));
    let late = {
        let (d, state) = (d.to_path_buf(), state.clone());
        std::thread::spawn(move || {
            let src = Stalled {
                inner: crate::keys::FileKeys::new(&d.join("keys")),
                state,
                first: false.into(),
            };
            open_store_in(&d.join("klatch.db"), &home(Box::new(src))).map(|_| ())
        })
    };
    wait_started(&state);
    rotate_key_in(&d.join("klatch.db"), &file_home(&d)).unwrap();
    release(&state);
    let r = late.join().unwrap();
    assert!(r.is_ok(), "{:?}", r.err());
}

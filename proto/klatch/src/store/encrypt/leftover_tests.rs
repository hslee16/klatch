//! What an open does with files under the conversion's two names (#2364): only a file that can be the conversion's
//! own leftover is destroyed, and everything else stays as it was.

use super::*;
use crate::store::insecure_test_key;
use crate::store::test_dir::TestDir;

/// An encrypted store with nothing beside it.
fn store(dir: &Path) -> PathBuf {
    let path = dir.join("rooms.db");
    let c = Connection::open(&path).unwrap();
    c.execute_batch("CREATE TABLE t(a TEXT); INSERT INTO t VALUES ('kept words');")
        .unwrap();
    drop(c);
    ensure_encrypted(&path, &insecure_test_key()).unwrap();
    path
}

/// What a conversion that died after the swap leaves: `content` under the second name, and the record that names it.
fn leave(path: &Path, content: &[u8]) -> PathBuf {
    let old = sidecar(path, ".old");
    std::fs::write(&old, content).unwrap();
    let dir = File::open(path.parent().unwrap()).unwrap();
    write_record(&sidecar(path, ".converting"), &old, &dir).unwrap();
    old
}

/// Open the store with `content` under the name `ext`, and check that the file is still there, byte for byte.
fn assert_kept(tag: &str, ext: &str, content: &[u8]) {
    let dir = TestDir::new(&format!("left-{tag}"));
    let path = store(&dir);
    let beside = sidecar(&path, ext);
    std::fs::write(&beside, content).unwrap();
    assert_eq!(
        ensure_encrypted(&path, &insecure_test_key()).unwrap(),
        Outcome::Nothing
    );
    assert_eq!(std::fs::read(&beside).ok().as_deref(), Some(content));
}

#[test]
fn a_copy_of_the_encrypted_store_under_the_old_name_is_kept() {
    let dir = TestDir::new("left-copy");
    let path = store(&dir);
    let old = sidecar(&path, ".old");
    std::fs::copy(&path, &old).unwrap();
    let before = std::fs::read(&old).unwrap();
    assert_eq!(
        ensure_encrypted(&path, &insecure_test_key()).unwrap(),
        Outcome::Nothing
    );
    assert_eq!(std::fs::read(&old).unwrap(), before);
}

#[test]
fn files_of_the_old_name_that_no_conversion_leaves_are_kept() {
    assert_kept("text", ".old", b"someone's own notes");
    assert_kept("empty", ".old", b"");
    // zeros, but shorter than any database the scrub could have been working on
    assert_kept("short-zeros", ".old", &[0u8; 100]);
    // a first sector that is not all zero is not what the scrub writes
    let mut mostly = vec![0u8; 4096];
    mostly[300] = 7;
    assert_kept("mostly-zeros", ".old", &mostly);
}

#[test]
fn a_link_of_the_old_name_to_the_encrypted_store_does_not_zero_the_store() {
    let dir = TestDir::new("left-link");
    let path = store(&dir);
    let old = sidecar(&path, ".old");
    std::os::unix::fs::symlink(&path, &old).unwrap();
    ensure_encrypted(&path, &insecure_test_key()).unwrap();
    check_opens(&path, &insecure_test_key()).unwrap();
    assert!(std::fs::symlink_metadata(&old).is_ok());
}

#[test]
fn a_directory_of_the_old_name_does_not_stop_the_open() {
    let dir = TestDir::new("left-dir");
    let path = store(&dir);
    let old = sidecar(&path, ".old");
    std::fs::create_dir(&old).unwrap();
    assert_eq!(
        ensure_encrypted(&path, &insecure_test_key()).unwrap(),
        Outcome::Nothing
    );
    assert!(old.is_dir());
}

#[test]
fn a_scrub_that_stopped_after_the_first_sector_is_finished() {
    let dir = TestDir::new("left-half");
    let path = store(&dir);
    let mut half = vec![0u8; 8192];
    half.extend_from_slice(b"rows of the plaintext store not yet overwritten");
    let old = leave(&path, &half);
    assert_eq!(
        ensure_encrypted(&path, &insecure_test_key()).unwrap(),
        Outcome::Scrubbed
    );
    assert!(!old.exists());
}

#[test]
fn the_copy_name_beside_an_encrypted_store_is_not_touched() {
    assert_kept("enc-own", ".encrypting", b"someone's own file");
    let dir = TestDir::new("left-enc-with-old");
    let path = store(&dir);
    let enc = sidecar(&path, ".encrypting");
    std::fs::write(&enc, b"someone's own file").unwrap();
    // a real leftover beside it is still scrubbed
    let old = leave(&path, &[PLAIN_HEADER.as_slice(), &[1u8; 500]].concat());
    assert_eq!(
        ensure_encrypted(&path, &insecure_test_key()).unwrap(),
        Outcome::Scrubbed
    );
    assert!(!old.exists());
    assert_eq!(std::fs::read(&enc).unwrap(), b"someone's own file");
}

#[test]
fn the_copy_name_with_no_store_is_not_touched() {
    let dir = TestDir::new("left-enc-alone");
    let path = dir.join("rooms.db");
    let enc = sidecar(&path, ".encrypting");
    std::fs::write(&enc, b"someone's own file").unwrap();
    ensure_encrypted(&path, &insecure_test_key()).unwrap();
    assert_eq!(std::fs::read(&enc).unwrap(), b"someone's own file");
}

#[test]
fn a_plaintext_database_under_the_copy_name_stops_the_conversion_untouched() {
    // the copy klatch writes is encrypted from its first page, so this file is not its own
    let dir = TestDir::new("left-enc-plain");
    let path = dir.join("rooms.db");
    let c = Connection::open(&path).unwrap();
    c.execute_batch("CREATE TABLE t(a TEXT);").unwrap();
    drop(c);
    let enc = sidecar(&path, ".encrypting");
    std::fs::copy(&path, &enc).unwrap();
    let before = std::fs::read(&enc).unwrap();
    // asked before a backup is written for the conversion, and again by the conversion
    for refused in [
        check_old_name(&path),
        ensure_encrypted(&path, &insecure_test_key()).map(drop),
    ] {
        let msg = refused.unwrap_err().to_string();
        assert!(
            msg.contains(".encrypting") && msg.contains("move it"),
            "{msg}"
        );
    }
    assert_eq!(std::fs::read(&enc).unwrap(), before);
    assert!(is_plaintext(&path));
}

#[test]
fn a_file_that_is_kept_does_not_make_an_open_take_the_exclusive_lock() {
    let dir = TestDir::new("left-lock");
    let path = store(&dir);
    std::fs::copy(&path, sidecar(&path, ".old")).unwrap();
    // another opener holds the shared lock; asking for the exclusive one would wait for it
    let other = lock_dir_shared(&path).unwrap();
    let (said, heard) = std::sync::mpsc::channel();
    let db = path.clone();
    let opener = std::thread::spawn(move || {
        said.send(ensure_encrypted(&db, &insecure_test_key()).is_ok())
            .ok();
    });
    let answer = heard.recv_timeout(Duration::from_secs(20));
    drop(other);
    opener.join().unwrap();
    assert_eq!(answer, Ok(true));
}

// The record of a conversion (#2561): only what it names is destroyed.

fn plaintext_bytes() -> Vec<u8> {
    [PLAIN_HEADER.as_slice(), &[9u8; 600]].concat()
}

#[test]
fn a_plaintext_database_a_person_put_under_the_old_name_is_kept() {
    // `mv rooms.db rooms.db.old` on an old plaintext install, to start fresh
    assert_kept("person-plain", ".old", &plaintext_bytes());
}

#[test]
fn a_plaintext_database_under_the_old_name_is_kept_beside_a_store_that_does_not_open() {
    let dir = TestDir::new("left-damaged");
    let path = store(&dir);
    std::fs::write(&path, vec![0x5Au8; 4096]).unwrap();
    let old = sidecar(&path, ".old");
    std::fs::write(&old, plaintext_bytes()).unwrap();
    ensure_encrypted(&path, &insecure_test_key()).unwrap();
    assert_eq!(std::fs::read(&old).unwrap(), plaintext_bytes());
}

#[test]
fn a_record_does_not_name_another_file_that_has_the_old_name_now() {
    let dir = TestDir::new("left-replaced");
    let path = store(&dir);
    let old = leave(&path, &plaintext_bytes());
    // the person moves the named file away and puts a plaintext database of their own under the name
    std::fs::remove_file(&old).unwrap();
    std::fs::write(&old, [PLAIN_HEADER.as_slice(), &[3u8; 700]].concat()).unwrap();
    let before = std::fs::read(&old).unwrap();
    assert_eq!(
        ensure_encrypted(&path, &insecure_test_key()).unwrap(),
        Outcome::Nothing
    );
    assert_eq!(std::fs::read(&old).unwrap(), before);
    assert!(
        !sidecar(&path, ".converting").exists(),
        "a record that names nothing was kept"
    );
}

#[test]
fn a_finished_conversion_leaves_no_record_and_no_second_name() {
    let dir = TestDir::new("left-done");
    let path = dir.join("rooms.db");
    let c = Connection::open(&path).unwrap();
    c.execute_batch("CREATE TABLE t(a TEXT); INSERT INTO t VALUES ('x');")
        .unwrap();
    drop(c);
    ensure_encrypted(&path, &insecure_test_key()).unwrap();
    assert!(!sidecar(&path, ".converting").exists());
    assert!(!sidecar(&path, ".old").exists());
}

#[test]
fn a_record_left_by_a_run_that_died_before_the_swap_is_removed() {
    let dir = TestDir::new("left-stale");
    let path = store(&dir);
    let rec = sidecar(&path, ".converting");
    std::fs::write(&rec, "klatch conversion record 1\n1 2 3\n").unwrap();
    assert_eq!(
        ensure_encrypted(&path, &insecure_test_key()).unwrap(),
        Outcome::Nothing
    );
    assert!(!rec.exists());
}

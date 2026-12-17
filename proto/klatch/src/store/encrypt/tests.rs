//! The checks inside the conversion path that the store-level tests cannot reach (#721): the copy verification, the
//! scrub loop, the row count of a conversion and the directory lock for a bare file name. Each test pins one thing a
//! mutant of the function once got away with (see proto/MUTANTS-RESULTS.md).

use super::*;
use crate::store::insecure_test_key;
use std::sync::mpsc;

const VERSION: i64 = 7;

fn scratch(tag: &str) -> crate::store::test_dir::TestDir {
    crate::store::test_dir::TestDir::new(&format!("enc-{tag}"))
}

/// A plaintext database of two tables (3 and 300 rows, the second spanning many pages) at `VERSION`.
fn plaintext_db(dir: &Path) -> PathBuf {
    let path = dir.join("rooms.db");
    let c = Connection::open(&path).unwrap();
    c.execute_batch("CREATE TABLE small(a INTEGER); CREATE TABLE big(a INTEGER, pad TEXT);")
        .unwrap();
    for i in 0..3 {
        c.execute("INSERT INTO small VALUES (?1)", params![i])
            .unwrap();
    }
    let pad = "x".repeat(100);
    for i in 0..300 {
        c.execute("INSERT INTO big VALUES (?1, ?2)", params![i, pad])
            .unwrap();
    }
    c.pragma_update(None, "user_version", VERSION).unwrap();
    path
}

/// The converted, encrypted store: 2 tables, `VERSION`, many pages.
fn encrypted_db(dir: &Path) -> PathBuf {
    let path = plaintext_db(dir);
    ensure_encrypted(&path, &insecure_test_key()).unwrap();
    path
}

fn refusal(r: Result<()>) -> String {
    r.expect_err("verify_copy accepted a bad copy").to_string()
}

#[test]
fn a_conversion_reports_its_table_and_row_counts() {
    let dir = scratch("counts");
    let path = plaintext_db(&dir);
    let outcome = ensure_encrypted(&path, &insecure_test_key()).unwrap();
    assert_eq!(
        outcome,
        Outcome::Encrypted {
            tables: 2,
            rows: 303
        }
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_good_copy_passes_verification() {
    let dir = scratch("verify-good");
    let path = encrypted_db(&dir);
    verify_copy(&path, &insecure_test_key(), VERSION, 2).unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_copy_with_a_missing_table_is_refused_on_that_alone() {
    let dir = scratch("verify-tables");
    let path = encrypted_db(&dir);
    // the copy holds 2 tables; the source had 3: only the table count is wrong
    let msg = refusal(verify_copy(&path, &insecure_test_key(), VERSION, 3));
    assert!(msg.contains("2 tables of 3"), "{msg}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_copy_with_the_wrong_schema_version_is_refused_on_that_alone() {
    let dir = scratch("verify-version");
    let path = encrypted_db(&dir);
    let msg = refusal(verify_copy(&path, &insecure_test_key(), VERSION + 1, 2));
    assert!(msg.contains("version 7 of 8"), "{msg}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_copy_with_a_damaged_page_is_refused_on_that_alone() {
    let dir = scratch("verify-page");
    let path = encrypted_db(&dir);
    let mut bytes = std::fs::read(&path).unwrap();
    assert!(
        bytes.len() > 5 * 4096,
        "the copy is too small to have a later page"
    );
    bytes[3 * 4096 + 100] ^= 0xFF; // a data page, not the schema page the table count reads
    std::fs::write(&path, bytes).unwrap();
    let msg = refusal(verify_copy(&path, &insecure_test_key(), VERSION, 2));
    assert!(msg.contains("2 tables of 2, version 7 of 7"), "{msg}");
    assert!(!msg.contains(", 0 page problems"), "{msg}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_copy_under_another_key_is_refused() {
    let dir = scratch("verify-key");
    let path = encrypted_db(&dir);
    let other = Key::from_bytes([9; 32]);
    assert!(verify_copy(&path, &other, VERSION, 2).is_err());
    std::fs::remove_dir_all(&dir).ok();
}

/// Run the scrub on its own thread so a loop that never ends fails the test instead of hanging it.
fn scrub_within(path: &Path, secs: u64) -> Result<()> {
    let (tx, rx) = mpsc::channel();
    let p = path.to_owned();
    std::thread::spawn(move || {
        let _ = tx.send(scrub_and_remove(&p));
    });
    rx.recv_timeout(Duration::from_secs(secs))
        .expect("the scrub did not finish")
}

#[test]
fn a_file_of_several_pages_is_zeroed_to_its_exact_length_before_removal() {
    let dir = scratch("scrub-pages");
    let (a, b) = (dir.join("a"), dir.join("b"));
    // two full 8 KiB chunks and a partial third: the loop must end exactly at the length
    let len = 8192 * 2 + 5;
    std::fs::write(&a, vec![0xAB; len]).unwrap();
    std::fs::hard_link(&a, &b).unwrap(); // the same inode under a second name, to read it after the removal
    scrub_within(&a, 30).unwrap();
    assert!(!a.exists());
    let left = std::fs::read(&b).unwrap();
    assert_eq!(left.len(), len, "the scrub changed the length");
    assert!(left.iter().all(|x| *x == 0), "some bytes were not zeroed");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_file_of_exactly_one_chunk_is_zeroed() {
    let dir = scratch("scrub-chunk");
    let (a, b) = (dir.join("a"), dir.join("b"));
    std::fs::write(&a, vec![0xCD; 8192]).unwrap();
    std::fs::hard_link(&a, &b).unwrap();
    scrub_within(&a, 30).unwrap();
    let left = std::fs::read(&b).unwrap();
    assert_eq!(left.len(), 8192);
    assert!(left.iter().all(|x| *x == 0));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn an_empty_file_is_removed_and_a_missing_one_is_an_error() {
    let dir = scratch("scrub-empty");
    let a = dir.join("a");
    std::fs::write(&a, b"").unwrap();
    scrub_within(&a, 30).unwrap();
    assert!(!a.exists());
    assert!(scrub_within(&dir.join("nope"), 30).is_err());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn leaving_write_ahead_mode_waits_while_another_connection_is_in_the_way_and_stops_on_a_real_error()
{
    let said = |r: rusqlite::Result<String>| mode_switch(r);
    assert!(matches!(said(Ok("delete".into())), Switch::Done));
    assert!(matches!(said(Ok("DELETE".into())), Switch::Done));
    // SQLite keeps the old mode, with no error, when another connection stops the change
    assert!(matches!(said(Ok("wal".into())), Switch::Wait));
    let failure = |code| {
        Err(rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(code),
            None,
        ))
    };
    assert!(matches!(
        said(failure(rusqlite::ffi::SQLITE_BUSY)),
        Switch::Wait
    ));
    assert!(matches!(
        said(failure(rusqlite::ffi::SQLITE_LOCKED)),
        Switch::Wait
    ));
    assert!(matches!(
        said(failure(rusqlite::ffi::SQLITE_NOTADB)),
        Switch::Failed(_)
    ));
}

#[test]
fn a_store_given_as_a_bare_file_name_locks_the_current_directory() {
    // the parent of "rooms.db" is the empty path, which means the current directory, not an error
    let f =
        lock_dir_shared(Path::new("rooms.db")).expect("a bare file name has no directory to open");
    drop(f);
}

#[test]
fn the_lock_is_on_the_directory_that_holds_the_store_not_on_the_current_one() {
    let dir = scratch("lock-dir");
    assert!(lock_dir_shared(&dir.join("rooms.db")).is_ok());
    // a directory that does not exist is an error; the current directory is not a fallback for it
    assert!(lock_dir_shared(&dir.join("missing").join("rooms.db")).is_err());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn an_error_of_the_conversion_escapes_the_text_it_carries() {
    // an open failure names the file, and the file name may hold anything (#1811)
    let m = io(
        "opening the current store",
        "no\u{1b}]0;PWN\u{202e}dir\u{200b}s",
    )
    .to_string();
    assert!(
        m.starts_with("encrypting the store: opening the current store: "),
        "{m}"
    );
    assert!(m.contains("no\\u{1b}]0;PWN\\u{202e}dir\\u{200b}s"), "{m}");
    assert!(
        !m.chars()
            .any(|c| c.is_control() || c == '\u{202e}' || c == '\u{200b}'),
        "{m}"
    );
}

#[test]
fn a_side_file_that_is_there_is_zeroed_and_removed() {
    let dir = scratch("side-present");
    let side = dir.join("rooms.db-wal");
    std::fs::write(&side, vec![0xAAu8; 20_000]).unwrap();
    // a second name for the same bytes shows they are overwritten, not only unlinked
    let alias = dir.join("alias");
    std::fs::hard_link(&side, &alias).unwrap();
    scrub_if_present(&side).unwrap();
    assert!(!side.exists());
    let left = std::fs::read(&alias).unwrap();
    assert_eq!(left.len(), 20_000);
    assert!(
        left.iter().all(|b| *b == 0),
        "the side file was not scrubbed"
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_side_file_that_is_not_there_is_fine() {
    let dir = scratch("side-missing");
    scrub_if_present(&dir.join("rooms.db-shm")).unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_side_file_that_cannot_be_scrubbed_is_an_error_not_a_pass() {
    // a directory exists but cannot be opened for writing: the failure must not be mistaken for "it vanished"
    let dir = scratch("side-stuck");
    let side = dir.join("rooms.db-wal");
    std::fs::create_dir(&side).unwrap();
    assert!(scrub_if_present(&side).is_err());
    assert!(side.exists());
    std::fs::remove_dir_all(&dir).ok();
}

/// A WAL database with a second connection that has read from it, so leaving WAL mode on the first is refused.
fn wal_with_another_reader(dir: &Path) -> (Connection, Connection) {
    let path = dir.join("rooms.db");
    let c = Connection::open(&path).unwrap();
    c.pragma_update(None, "journal_mode", "WAL").unwrap();
    c.execute_batch("CREATE TABLE t(a)").unwrap();
    let other = Connection::open(&path).unwrap();
    other
        .query_row("SELECT count(*) FROM t", [], |r| r.get::<_, i64>(0))
        .unwrap();
    (c, other)
}

#[test]
fn leaving_write_ahead_mode_keeps_asking_until_the_other_connection_lets_go() {
    let dir = scratch("wal-wait");
    let (c, other) = wal_with_another_reader(&dir);
    // BUSY_WAIT is 300 ms under test: the other connection goes after about a third of it
    let gone = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        drop(other);
    });
    let r = leave_write_ahead_mode(&c);
    gone.join().unwrap();
    assert!(r.is_ok(), "gave up while the wait was not over: {r:?}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn leaving_write_ahead_mode_gives_up_only_once_the_wait_is_over() {
    let dir = scratch("wal-giveup");
    let (c, other) = wal_with_another_reader(&dir);
    let started = std::time::Instant::now();
    let r = leave_write_ahead_mode(&c);
    assert!(r.is_err());
    assert!(started.elapsed() >= BUSY_WAIT, "{:?}", started.elapsed());
    drop(other);
    std::fs::remove_dir_all(&dir).ok();
}

// A crash, or a failed rename, between the two steps of the swap (#2363).

/// What a run that died between the link and the rename leaves: the plaintext under both names, and a copy.
fn died_in_the_swap(dir: &Path) -> (PathBuf, PathBuf) {
    let path = plaintext_db(dir);
    let old = sidecar(&path, ".old");
    std::fs::hard_link(&path, &old).unwrap();
    std::fs::write(
        sidecar(&path, ".encrypting"),
        b"a copy that was never put in place",
    )
    .unwrap();
    (path, old)
}

#[test]
fn a_run_that_died_between_the_link_and_the_rename_is_finished_by_the_next_one() {
    let dir = scratch("swap-died");
    let (path, old) = died_in_the_swap(&dir);
    let outcome = ensure_encrypted(&path, &insecure_test_key()).unwrap();
    assert_eq!(
        outcome,
        Outcome::Encrypted {
            tables: 2,
            rows: 303
        }
    );
    check_opens(&path, &insecure_test_key()).unwrap();
    assert!(!old.exists());
    assert!(!sidecar(&path, ".encrypting").exists());
}

#[test]
fn a_file_of_the_old_name_that_is_not_the_store_is_left_alone_and_the_refusal_says_why() {
    let dir = scratch("swap-other");
    let path = plaintext_db(&dir);
    let old = sidecar(&path, ".old");
    // an exact copy is still another file: only a second name of the store itself is known to hold nothing more
    let kept_copy = std::fs::read(&path).unwrap();
    for kept in [kept_copy, b"someone's own file".to_vec()] {
        std::fs::write(&old, &kept).unwrap();
        let msg = ensure_encrypted(&path, &insecure_test_key())
            .unwrap_err()
            .to_string();
        assert!(msg.contains(".old") && msg.contains("move it"), "{msg}");
        assert_eq!(std::fs::read(&old).unwrap(), kept);
        assert!(is_plaintext(&path), "the store was converted anyway");
        assert!(!sidecar(&path, ".encrypting").exists());
        std::fs::remove_file(&old).unwrap();
    }
}

#[test]
fn a_dangling_link_of_the_old_name_is_refused_before_the_store_is_copied() {
    let dir = scratch("swap-dangling");
    let path = plaintext_db(&dir);
    let old = sidecar(&path, ".old");
    std::os::unix::fs::symlink(dir.join("nowhere"), &old).unwrap();
    let msg = ensure_encrypted(&path, &insecure_test_key())
        .unwrap_err()
        .to_string();
    assert!(msg.contains("move it"), "{msg}");
    assert!(std::fs::symlink_metadata(&old).is_ok());
    assert!(is_plaintext(&path));
}

#[test]
fn a_swap_whose_rename_fails_takes_its_second_name_back() {
    let dir = scratch("swap-rename");
    let path = plaintext_db(&dir);
    let before = std::fs::read(&path).unwrap();
    let old = sidecar(&path, ".old");
    // there is no copy to rename
    assert!(swap(&path, &sidecar(&path, ".encrypting"), &old).is_err());
    assert!(!old.exists(), "the second name was left behind");
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[test]
fn a_second_name_of_an_encrypted_store_is_removed_without_zeroing_the_store() {
    // a person who copies an encrypted store over the database of a stuck conversion writes through both names
    let dir = scratch("swap-same");
    let path = encrypted_db(&dir);
    let old = sidecar(&path, ".old");
    std::fs::hard_link(&path, &old).unwrap();
    ensure_encrypted(&path, &insecure_test_key()).unwrap();
    assert!(!old.exists());
    check_opens(&path, &insecure_test_key()).unwrap();
}

#[test]
fn no_consent_refuses_a_plaintext_file_under_the_lock_and_leaves_it() {
    let d = scratch("noconsent");
    let path = plaintext_db(&d);
    let before = std::fs::read(&path).unwrap();
    let err = ensure_encrypted_consenting(&path, &insecure_test_key(), None)
        .unwrap_err()
        .to_string();
    assert!(err.contains("KLATCH_MIGRATE_PLAINTEXT"), "{err}");
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[test]
fn consent_runs_its_step_under_the_lock_before_the_conversion() {
    let d = scratch("consent-step");
    let path = plaintext_db(&d);
    let seen = std::cell::Cell::new(false);
    let step = || {
        assert!(is_plaintext(&path), "the step runs before the conversion");
        seen.set(true);
        Ok(())
    };
    ensure_encrypted_consenting(&path, &insecure_test_key(), Some(&step)).unwrap();
    assert!(seen.get() && !is_plaintext(&path));
}

#[test]
fn a_conversion_that_gives_up_on_another_connection_says_busy() {
    let dir = scratch("busy");
    let path = plaintext_db(&dir);
    let other = Connection::open(&path).unwrap();
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    let said = ensure_encrypted(&path, &insecure_test_key());
    assert!(matches!(said, Err(Error::Busy(_))), "{said:?}");
}

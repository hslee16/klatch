//! #1809: a store error that names a backup, an archive or a store file escapes the path, which came from a flag, an
//! environment variable or a file name. Every test makes the real call fail on a path holding an escape sequence, a
//! bidi override and a zero width character, and checks the error text.

use super::super::{archive, archive_keys};
use super::*;
use crate::domain::path_echo_fixture::{NASTY, Scratch, clean, nasty_gone, no_raw};
use crate::store::{
    archives_to_rekey, check_store, insecure_test_key, list_archives, resealable_archives,
    wrap_archives,
};
use std::path::{Path, PathBuf};

fn msg<T>(r: crate::domain::Result<T>) -> String {
    match r {
        Ok(_) => panic!("the call was expected to fail"),
        Err(e) => e.to_string(),
    }
}

/// A directory below a plain file: it cannot be listed, and the failure is not "not found".
fn under_a_file(s: &Scratch) -> PathBuf {
    let blocker = s.0.join("blocker");
    std::fs::write(&blocker, b"x").unwrap();
    blocker.join(NASTY)
}

/// A file named like an archive that is no database at all.
fn junk_archive(dir: &Path) -> PathBuf {
    let file = dir.join("junk.db");
    std::fs::write(&file, vec![7u8; 4096]).unwrap();
    file
}

#[test]
fn an_archive_directory_that_cannot_be_listed_is_escaped() {
    let s = Scratch::new("pe-list");
    clean(&msg(list_archives(&under_a_file(&s), &insecure_test_key())));
}

#[test]
fn the_archive_files_to_rekey_escape_the_directory_and_each_stuck_file() {
    let s = Scratch::new("pe-rekey");
    let (old, new) = (insecure_test_key(), crate::keys::Key::from_bytes([9; 32]));
    clean(&msg(archives_to_rekey(&under_a_file(&s), &old, &new)));
    let dir = s.nasty();
    junk_archive(&dir);
    clean(&msg(archives_to_rekey(&dir, &old, &new)));
}

#[test]
fn an_archive_that_would_overwrite_a_file_names_it_escaped() {
    let s = Scratch::new("pe-exists");
    let st = store();
    st.join("r", "alice", 1).unwrap();
    st.post(Seat::new("r", "alice"), "old", 10).unwrap();
    let out = s.nasty().join("a.db");
    std::fs::write(&out, b"x").unwrap();
    clean(&msg(st.archive_before(
        "r",
        500,
        &out,
        &insecure_test_key(),
    )));
}

#[test]
fn a_backup_that_would_overwrite_a_file_names_it_escaped() {
    let s = Scratch::new("pe-backup");
    let out = s.nasty().join("b.db");
    std::fs::write(&out, b"x").unwrap();
    clean(&msg(store().backup_to(&out, &insecure_test_key())));
}

#[test]
fn a_store_that_does_not_open_is_named_escaped() {
    let s = Scratch::new("pe-check");
    let file = junk_archive(&s.nasty());
    clean(&msg(check_store(&file, &insecure_test_key())));
}

#[test]
fn the_label_key_moves_name_an_archive_file_that_cannot_be_read_escaped() {
    let s = Scratch::new("pe-label");
    let dir = s.nasty();
    junk_archive(&dir);
    let (key, other) = (insecure_test_key(), crate::keys::Key::from_bytes([9; 32]));
    clean(&msg(resealable_archives(
        &dir, &key, "private", &key, &other,
    )));
    clean(&msg(wrap_archives(&dir, &key, "private", &other)));
}

#[test]
fn the_failed_copy_put_and_count_messages_escape_the_file() {
    let file = nasty_gone();
    let io = std::io::Error::other("disk full");
    clean(&archive_keys::copy_failed(&file, &io).to_string());
    clean(&archive_keys::place_failed(&file, &io).to_string());
    clean(&archive::place_failed(&file, &io).to_string());
    clean(&archive::count_mismatch(&file, 3, 2).to_string());
}

// #1811: a rusqlite open failure carries the path in its own text ("unable to open database file: <path>"), so the
// mapping of the error must escape it, wherever a store is opened.

/// Three ways a store cannot be opened: the parent is missing, the parent is a file, the path is a directory.
fn unopenable(s: &Scratch) -> Vec<PathBuf> {
    let dir_as_store = s.nasty();
    vec![nasty_gone(), under_a_file(s), dir_as_store]
}

/// A directory in place of the file fails with SQLite's "disk I/O error", which names no path.
fn tidy(m: &str) {
    no_raw(m);
    assert!(!m.is_empty());
}

fn plain_message(text: &str) {
    assert!(
        text.is_ascii() && !text.chars().any(|c| c.is_control()),
        "{text:?}"
    );
}

#[test]
fn opening_a_store_that_cannot_be_opened_escapes_the_path() {
    let s = Scratch::new("pe-open");
    let key = insecure_test_key();
    for p in unopenable(&s) {
        let m = msg(SqliteStore::open(&p, &key));
        clean(&m);
        assert!(m.contains("unable to open"), "{m}");
    }
}

#[test]
fn the_read_only_probes_escape_the_path_of_a_store_that_cannot_be_opened() {
    let s = Scratch::new("pe-probe");
    let key = insecure_test_key();
    let q = crate::store::Census {
        action: "a",
        targets: &["x"],
        since: 0,
        until: 1,
        cap: 1,
    };
    for p in unopenable(&s) {
        tidy(&msg(SqliteStore::read_growth(&p, &key)));
        tidy(&msg(SqliteStore::read_audit_census(&p, &key, &q)));
        tidy(&msg(SqliteStore::read_policy_has(&p, &key, "k")));
        tidy(&msg(SqliteStore::read_member_modes(&p, &key)));
    }
}

#[test]
fn check_store_escapes_the_path_of_a_store_that_cannot_be_opened() {
    let s = Scratch::new("pe-chk-open");
    for p in unopenable(&s) {
        // a directory in place of the file fails with SQLite's "disk I/O error", which names no path
        let m = msg(check_store(&p, &insecure_test_key()));
        no_raw(&m);
        assert!(!m.is_empty());
    }
}

#[test]
fn the_open_error_of_a_plain_path_reads_as_before() {
    let p = Path::new("/nonexistent-klatch-1811/store.db");
    let m = msg(SqliteStore::open(p, &insecure_test_key()));
    plain_message(&m);
    assert!(m.contains("unable to open database file"), "{m}");
    assert!(m.contains("/nonexistent-klatch-1811/store.db"), "{m}");
}

/// SQLite's own text with the hostile characters of the fixture, as a rusqlite error.
fn hostile_error(code: i32) -> rusqlite::Error {
    rusqlite::Error::SqliteFailure(
        rusqlite::ffi::Error::new(code),
        Some(format!("unable to open database file: {NASTY}")),
    )
}

#[test]
fn the_error_mapping_escapes_the_text_of_a_busy_and_of_any_other_failure() {
    use super::super::be;
    // a busy or locked database is its own kind of error, and it escapes too
    for code in [rusqlite::ffi::SQLITE_BUSY, rusqlite::ffi::SQLITE_LOCKED] {
        let e = be(hostile_error(code));
        assert!(matches!(e, crate::domain::Error::Busy(_)), "{e:?}");
        clean(&e.to_string());
    }
    let e = be(hostile_error(rusqlite::ffi::SQLITE_CANTOPEN));
    assert!(matches!(e, crate::domain::Error::Backend(_)), "{e:?}");
    clean(&e.to_string());
}

#[test]
fn the_not_an_archive_state_escapes_the_text_of_the_failure() {
    let m = archive::not_an_archive(&hostile_error(rusqlite::ffi::SQLITE_CANTOPEN));
    assert!(m.starts_with("not an archive: "), "{m}");
    clean(&m);
}

//! A connection that cannot read a store must not checkpoint its log when it closes (#2667): SQLite would write log
//! frames into the damaged file and remove the log, and the log may be all that is left of the data. Checkpointing is
//! deferred until the first successful read; a healthy store still checkpoints on close as before.

use super::*;

fn key() -> crate::keys::Key {
    crate::keys::Key::from_bytes([7; 32])
}

fn sidecar(path: &std::path::Path, suffix: &str) -> std::path::PathBuf {
    let mut s = path.as_os_str().to_os_string();
    s.push(suffix);
    s.into()
}

/// A store with data whose log is still full: the files are copied while a connection holds the log open.
fn store_with_log(dir: &crate::store::test_dir::TestDir) -> std::path::PathBuf {
    let live = dir.join("live.db");
    let store = SqliteStore::open(&live, &key()).unwrap();
    store
        .conn
        .execute_batch("CREATE TABLE filler(a INTEGER, b TEXT);")
        .unwrap();
    for i in 0..50 {
        store
            .conn
            .execute_batch(&format!("INSERT INTO filler VALUES ({i}, 'x');"))
            .unwrap();
    }
    let copy = dir.join("copy.db");
    std::fs::copy(&live, &copy).unwrap();
    std::fs::copy(sidecar(&live, "-wal"), sidecar(&copy, "-wal")).unwrap();
    assert!(std::fs::metadata(sidecar(&copy, "-wal")).unwrap().len() > 0);
    copy
}

#[test]
fn a_store_that_will_not_unlock_keeps_its_log_and_its_file() {
    let dir = crate::store::test_dir::TestDir::new("defer-ckpt-key");
    let copy = store_with_log(&dir);
    let wal = sidecar(&copy, "-wal");
    let file_before = std::fs::read(&copy).unwrap();
    let wal_before = std::fs::read(&wal).unwrap();
    let wrong = crate::keys::Key::from_bytes([8; 32]);
    assert!(SqliteStore::open(&copy, &wrong).is_err());
    assert_eq!(std::fs::read(&wal).unwrap(), wal_before, "the log changed");
    assert_eq!(
        std::fs::read(&copy).unwrap(),
        file_before,
        "the file changed"
    );
}

#[test]
fn a_damaged_file_with_a_log_keeps_both_after_a_failed_open() {
    let dir = crate::store::test_dir::TestDir::new("defer-ckpt-damaged");
    let copy = store_with_log(&dir);
    let wal = sidecar(&copy, "-wal");
    let mut bytes = std::fs::read(&copy).unwrap();
    for b in bytes.iter_mut().take(100) {
        *b = 0xA5;
    }
    std::fs::write(&copy, &bytes).unwrap();
    let wal_before = std::fs::read(&wal).unwrap();
    assert!(SqliteStore::open(&copy, &key()).is_err());
    assert_eq!(std::fs::read(&wal).unwrap(), wal_before, "the log changed");
    assert_eq!(std::fs::read(&copy).unwrap(), bytes, "the file changed");
}

#[test]
fn a_healthy_store_still_checkpoints_when_the_last_connection_closes() {
    let dir = crate::store::test_dir::TestDir::new("defer-ckpt-healthy");
    let path = dir.join("rooms.db");
    {
        let store = SqliteStore::open(&path, &key()).unwrap();
        store
            .conn
            .execute_batch("CREATE TABLE t(a INTEGER); INSERT INTO t VALUES (1);")
            .unwrap();
        let flag: bool = store
            .conn
            .db_config(rusqlite::config::DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE)
            .unwrap();
        assert!(!flag, "checkpoint on close is still deferred after a read");
    }
    let wal_len = std::fs::metadata(sidecar(&path, "-wal"))
        .map(|m| m.len())
        .unwrap_or(0);
    assert_eq!(wal_len, 0, "the log was not checkpointed on close");
}

//! An empty store file beside a log is a lost store, not a new one (#2460): SQLite would remove the log of an empty
//! database and klatch would create a schema over the loss, so the open is refused and the log is left as it was.

use super::*;

fn key() -> crate::keys::Key {
    crate::keys::Key::from_bytes([7; 32])
}

fn sidecar(path: &std::path::Path, suffix: &str) -> std::path::PathBuf {
    let mut s = path.as_os_str().to_os_string();
    s.push(suffix);
    s.into()
}

#[test]
fn an_empty_store_file_beside_a_non_empty_log_is_refused_and_the_log_is_kept() {
    let dir = crate::store::test_dir::TestDir::new("empty-with-log");
    let path = dir.join("rooms.db");
    std::fs::write(&path, b"").unwrap();
    let wal = sidecar(&path, "-wal");
    std::fs::write(&wal, vec![9u8; 4096]).unwrap();
    let err = SqliteStore::open(&path, &key()).err().expect("refused");
    let text = err.to_string();
    assert!(text.contains("klatch admin restore"), "{text}");
    assert!(text.contains("klatch doctor"), "{text}");
    assert_eq!(std::fs::read(&wal).unwrap(), vec![9u8; 4096]);
    assert_eq!(std::fs::metadata(&path).unwrap().len(), 0);
}

#[test]
fn an_empty_store_file_with_no_log_or_an_empty_log_is_still_a_new_store() {
    let dir = crate::store::test_dir::TestDir::new("empty-with-log");
    let path = dir.join("rooms.db");
    std::fs::write(&path, b"").unwrap();
    std::fs::write(sidecar(&path, "-wal"), b"").unwrap();
    SqliteStore::open(&path, &key()).unwrap();
    let fresh = dir.join("fresh.db");
    SqliteStore::open(&fresh, &key()).unwrap();
}

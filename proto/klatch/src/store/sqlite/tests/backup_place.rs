//! A backup is put in place without replacing anything, under a partial name of its own, never readable by others
//! (#2374).

use super::*;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

fn key() -> crate::keys::Key {
    crate::store::insecure_test_key()
}

fn partials(dir: &std::path::Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".partial"))
        .collect()
}

#[test]
fn a_file_that_appears_before_placement_is_not_replaced() {
    let path = temp_db("bk-race");
    let s = SqliteStore::open(&path, &key()).unwrap();
    let out = path.with_file_name("backup.db");
    let err = s
        .backup_to_hooked(&out, &key(), &|_| {
            std::fs::write(&out, b"precious").unwrap();
        })
        .unwrap_err()
        .to_string();
    assert!(err.contains("a backup never overwrites a file"), "{err}");
    assert_eq!(std::fs::read(&out).unwrap(), b"precious");
    assert!(partials(path.parent().unwrap()).is_empty());
    std::fs::remove_dir_all(path.parent().unwrap()).ok();
}

#[test]
fn two_backups_to_one_target_do_not_share_a_partial() {
    let path = temp_db("bk-two");
    let s = SqliteStore::open(&path, &key()).unwrap();
    let out = path.with_file_name("backup.db");
    let seen: std::cell::RefCell<Vec<PathBuf>> = Default::default();
    // the second backup runs while the first one's partial exists, and must not touch it
    let r = s.backup_to_hooked(&out, &key(), &|first| {
        seen.borrow_mut().push(first.to_path_buf());
        s.backup_to_hooked(&out, &key(), &|second| {
            seen.borrow_mut().push(second.to_path_buf());
            assert!(first.exists(), "the second run removed the first partial");
        })
        .unwrap();
    });
    let seen = seen.into_inner();
    assert_eq!(seen.len(), 2);
    assert_ne!(seen[0], seen[1]);
    assert!(r.is_err(), "the first lost the race and must refuse");
    assert!(SqliteStore::open(&out, &key()).is_ok());
    assert!(partials(path.parent().unwrap()).is_empty());
    std::fs::remove_dir_all(path.parent().unwrap()).ok();
}

#[test]
fn the_partial_is_private_from_the_start() {
    let path = temp_db("bk-mode");
    let s = SqliteStore::open(&path, &key()).unwrap();
    let out = path.with_file_name("backup.db");
    let mode = std::cell::Cell::new(0);
    s.backup_to_hooked(&out, &key(), &|p| {
        mode.set(std::fs::metadata(p).unwrap().permissions().mode() & 0o777);
    })
    .unwrap();
    assert_eq!(mode.get(), 0o600);
    assert_eq!(
        std::fs::metadata(&out).unwrap().permissions().mode() & 0o777,
        0o600
    );
    std::fs::remove_dir_all(path.parent().unwrap()).ok();
}

#[test]
fn a_normal_backup_opens_and_leaves_no_partial() {
    let path = temp_db("bk-ok");
    let s = SqliteStore::open(&path, &key()).unwrap();
    let out = path.with_file_name("backup.db");
    s.backup_to(&out, &key()).unwrap();
    assert!(SqliteStore::open(&out, &key()).is_ok());
    assert!(partials(path.parent().unwrap()).is_empty());
    std::fs::remove_dir_all(path.parent().unwrap()).ok();
}

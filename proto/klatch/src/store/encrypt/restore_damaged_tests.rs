//! `restore_backup` over a current store that does not open (#2365): the case restore exists for. The damaged file
//! and its log are kept, byte for byte, under a name nothing removes, and the "alone" rule of #2362 still holds.

use super::restore_tests::{another_process_holding, another_process_is_refused};
use super::*;
use crate::store::areas::*;
use crate::store::{Seat, SqliteStore, insecure_test_key as key};

struct Fixture {
    dir: crate::store::test_dir::TestDir,
    db: PathBuf,
    backup: PathBuf,
}

/// A store of many pages with one backed up message and more after the backup.
fn fixture(tag: &str) -> Fixture {
    let dir = crate::store::test_dir::TestDir::new(&format!("restore-damaged-{tag}"));
    let db = dir.join("rooms.db");
    let backup = dir.join("backup.db");
    let s = SqliteStore::open(&db, &key()).unwrap();
    s.join("r", "alice", 1).unwrap();
    post(&s, "before", 2);
    s.backup_to(&backup, &key()).unwrap();
    post(&s, "after the backup", 3);
    drop(s);
    Fixture { dir, db, backup }
}

fn post(s: &SqliteStore, body: &str, ts: i64) {
    s.post(Seat::new("r", "alice"), body, ts).unwrap();
}

fn bodies_at(path: &Path) -> Vec<String> {
    SqliteStore::open(path, &key())
        .unwrap()
        .tail("r", 0, 20)
        .unwrap()
        .into_iter()
        .map(|m| m.body)
        .collect()
}

/// The bytes of a real log of this store, taken while it was open.
fn a_log(db: &Path) -> Vec<u8> {
    let s = SqliteStore::open(db, &key()).unwrap();
    post(&s, "in the log", 4);
    std::fs::read(sidecar(db, "-wal")).unwrap()
}

const KINDS: [&str; 5] = ["garbage", "first-page", "short", "half", "all-but-first"];

fn damage(db: &Path, kind: &str) -> Vec<u8> {
    let mut b = std::fs::read(db).unwrap();
    let n = b.len();
    match kind {
        "garbage" => b = vec![7; 9000],
        "first-page" => b[..4096].fill(7),
        "short" => b.truncate(100),
        "half" => b.truncate(n / 2),
        "all-but-first" => b[4096..].fill(7),
        "empty" => b.clear(),
        other => panic!("no such damage: {other}"),
    }
    std::fs::write(db, &b).unwrap();
    b
}

impl Fixture {
    fn restore(&self) -> Result<()> {
        restore_backup(&self.db, &self.backup, &key(), &|_| {}).map(drop)
    }

    fn kept(&self, ext: &str) -> PathBuf {
        sidecar(&self.db, &format!(".damaged{ext}"))
    }

    /// Everything in the directory, by name and content.
    fn files(&self) -> Vec<(String, Vec<u8>)> {
        let mut all: Vec<_> = std::fs::read_dir(self.dir.join("."))
            .unwrap()
            .map(|e| {
                let e = e.unwrap();
                (
                    e.file_name().to_string_lossy().into_owned(),
                    std::fs::read(e.path()).unwrap(),
                )
            })
            .collect();
        all.sort();
        all
    }
}

#[test]
fn a_damaged_store_is_replaced_and_kept_byte_for_byte() {
    for kind in KINDS {
        let f = fixture(kind);
        let broken = damage(&f.db, kind);
        f.restore().unwrap_or_else(|e| panic!("{kind}: {e}"));
        assert_eq!(bodies_at(&f.db), ["before"], "{kind}");
        assert_eq!(std::fs::read(f.kept("")).unwrap(), broken, "{kind}");
        assert!(!sidecar(&f.db, ".restoring").exists(), "{kind}");
        assert!(!sidecar(&f.db, ".before-restore").exists(), "{kind}");
    }
}

#[test]
fn the_log_of_a_damaged_store_is_kept_beside_it_and_not_applied_to_the_backup() {
    for kind in KINDS.into_iter().chain(["empty"]) {
        let f = fixture(&format!("log-{kind}"));
        let log = a_log(&f.db);
        let broken = damage(&f.db, kind);
        std::fs::write(sidecar(&f.db, "-wal"), &log).unwrap();
        f.restore().unwrap_or_else(|e| panic!("{kind}: {e}"));
        assert_eq!(std::fs::read(f.kept("")).unwrap(), broken, "{kind}");
        assert_eq!(std::fs::read(f.kept("-wal")).unwrap(), log, "{kind}");
        assert!(!sidecar(&f.db, "-wal").exists(), "{kind}");
        assert_eq!(bodies_at(&f.db), ["before"], "{kind}");
    }
}

#[test]
fn a_kept_damaged_store_survives_every_later_restore() {
    let f = fixture("twice");
    let first = damage(&f.db, "garbage");
    f.restore().unwrap();
    let second = damage(&f.db, "first-page");
    f.restore().unwrap();
    f.restore().unwrap();
    assert_eq!(std::fs::read(f.kept("")).unwrap(), first);
    assert_eq!(std::fs::read(f.kept("-2")).unwrap(), second);
}

#[test]
fn a_damaged_restore_leaves_the_copy_an_earlier_restore_kept() {
    let f = fixture("earlier");
    f.restore().unwrap();
    let earlier = std::fs::read(sidecar(&f.db, ".before-restore")).unwrap();
    damage(&f.db, "garbage");
    f.restore().unwrap();
    assert_eq!(
        std::fs::read(sidecar(&f.db, ".before-restore")).unwrap(),
        earlier
    );
}

#[test]
fn a_store_under_another_key_is_kept_whole_and_still_opens_with_it() {
    let f = fixture("other-key");
    let other = Key::from_bytes([3; 32]);
    std::fs::remove_file(&f.db).unwrap();
    SqliteStore::open(&f.db, &other)
        .unwrap()
        .join("theirs", "bob", 1)
        .unwrap();
    f.restore().unwrap();
    assert_eq!(bodies_at(&f.db), ["before"]);
    let theirs = SqliteStore::open(&f.kept(""), &other).unwrap();
    assert_eq!(theirs.members("theirs").unwrap().len(), 1);
}

/// A holder in this process, which a plain `fcntl` probe would not see.
#[test]
fn a_damaged_store_a_connection_still_has_open_is_not_replaced() {
    let f = fixture("held");
    let held = SqliteStore::open(&f.db, &key()).unwrap();
    post(&held, "held", 4);
    let mut b = std::fs::read(&f.db).unwrap();
    b[..4096].fill(7);
    std::fs::write(&f.db, &b).unwrap();
    let before = f.files();
    let said = f
        .restore()
        .expect_err("replaced under a holder")
        .to_string();
    assert!(said.contains("has the store open"), "{said}");
    assert!(said.contains("nothing was restored"), "{said}");
    assert_eq!(names(&f.files()), names(&before));
    assert_eq!(std::fs::read(&f.db).unwrap(), b);
    drop(held);
}

fn names(files: &[(String, Vec<u8>)]) -> Vec<&str> {
    files.iter().map(|(n, _)| n.as_str()).collect()
}

/// A server that opened the store before it was damaged still has it: refused while it lives.
#[test]
fn a_damaged_store_another_process_has_open_is_not_replaced() {
    for kind in ["first-page", "all-but-first"] {
        let f = fixture(&format!("process-{kind}"));
        let mut child = another_process_holding(&f.db);
        // what the other process committed is in its log; the damage is to the main file
        let broken = damage(&f.db, kind);
        let log = std::fs::read(sidecar(&f.db, "-wal")).unwrap();
        let refused = f.restore();
        let at_the_path = std::fs::read(&f.db).unwrap();
        let log_after = std::fs::read(sidecar(&f.db, "-wal"));
        child.kill().unwrap();
        child.wait().unwrap();
        let said = refused.expect_err(kind).to_string();
        assert!(said.contains("has the store open"), "{kind}: {said}");
        assert_eq!(at_the_path, broken, "{kind}");
        assert_eq!(log_after.unwrap(), log, "{kind}");
        assert!(!f.kept("").exists(), "{kind}");
        // the holder died with the store open: its log is still there, as it was (#2589)
        assert_eq!(
            std::fs::read(sidecar(&f.db, "-wal")).unwrap(),
            log,
            "{kind}"
        );
        // nobody holds it now
        f.restore().unwrap_or_else(|e| panic!("{kind}: {e}"));
        assert_eq!(std::fs::read(f.kept("-wal")).unwrap(), log, "{kind}");
    }
}

#[test]
fn a_plaintext_database_at_the_store_path_is_still_refused_untouched() {
    let f = fixture("plaintext");
    std::fs::remove_file(&f.db).unwrap();
    crate::store::sqlcipher_ready();
    Connection::open(&f.db)
        .unwrap()
        .execute_batch("CREATE TABLE t(a)")
        .unwrap();
    let before = f.files();
    f.restore().expect_err("replaced a plaintext database");
    assert_eq!(f.files(), before);
}

/// A failure that does not say the file is damaged is not taken for damage.
#[cfg(unix)]
#[test]
fn a_store_that_may_not_be_read_is_refused_and_not_replaced() {
    use std::os::unix::fs::PermissionsExt;
    let f = fixture("denied");
    std::fs::set_permissions(&f.db, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::read(&f.db).is_ok() {
        return; // the superuser reads it anyway
    }
    let done = f.restore();
    std::fs::set_permissions(&f.db, std::fs::Permissions::from_mode(0o600)).unwrap();
    done.expect_err("replaced a store that could not be read");
    assert!(!f.kept("").exists());
    assert_eq!(bodies_at(&f.db), ["before", "after the backup"]);
}

/// The lock is held until the backup is in place, not only asked for: a second taker is refused while the first lives.
#[test]
fn the_lock_on_a_damaged_store_is_kept_after_the_read_fails() {
    for kind in KINDS.into_iter().chain(["empty"]) {
        for log in [false, true] {
            let f = fixture(&format!("kept-lock-{kind}-{log}"));
            let bytes = a_log(&f.db);
            damage(&f.db, kind);
            if log {
                std::fs::write(sidecar(&f.db, "-wal"), &bytes).unwrap();
            }
            let held = hold_damaged_alone(&f.db).unwrap_or_else(|e| panic!("{kind} {log}: {e}"));
            assert!(
                another_process_is_refused(&f.db),
                "{kind} {log}: another process got the lock"
            );
            drop(held);
        }
    }
}

/// A log of the damaged store that cannot be cleared stops the restore: left there, it would be applied to the backup.
#[test]
fn a_log_that_cannot_be_cleared_stops_the_restore() {
    let f = fixture("stuck-log");
    damage(&f.db, "garbage");
    std::fs::create_dir_all(sidecar(&f.db, "-shm").join("held")).unwrap();
    let said = set_aside_damaged(&f.db)
        .map(drop)
        .expect_err("went on with a log left behind")
        .to_string();
    assert!(said.contains("clearing the damaged store's log"), "{said}");
}

/// SQLite takes no exclusive lock on a file it opened for reading only, so such a store is not replaced.
#[cfg(unix)]
#[test]
fn a_damaged_store_that_may_not_be_written_is_not_replaced() {
    use std::os::unix::fs::PermissionsExt;
    let f = fixture("read-only");
    let broken = damage(&f.db, "garbage");
    std::fs::set_permissions(&f.db, std::fs::Permissions::from_mode(0o400)).unwrap();
    if std::fs::OpenOptions::new().write(true).open(&f.db).is_ok() {
        return; // the superuser writes it anyway
    }
    let said = f
        .restore()
        .expect_err("replaced without a lock")
        .to_string();
    assert!(said.contains("nothing was restored"), "{said}");
    assert_eq!(std::fs::read(&f.db).unwrap(), broken);
    assert!(!f.kept("").exists());
}

//! `restore_backup` swaps the store only when nobody else has it open (#2362). A connection that survives the swap
//! keeps the replaced file: its writes are lost, and a log folded in under it can lose commits from the kept copy.

use super::*;
use crate::store::areas::*;
use crate::store::{Seat, SqliteStore, insecure_test_key as key};
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};

/// A store with one message, a backup of it, and then one more message that only the current store has.
struct Fixture {
    _dir: crate::store::test_dir::TestDir,
    db: PathBuf,
    backup: PathBuf,
}

fn fixture(tag: &str) -> Fixture {
    let dir = crate::store::test_dir::TestDir::new(&format!("restore-{tag}"));
    let db = dir.join("rooms.db");
    let backup = dir.join("backup.db");
    let s = SqliteStore::open(&db, &key()).unwrap();
    s.join("r", "alice", 1).unwrap();
    post(&s, "before", 2);
    s.backup_to(&backup, &key()).unwrap();
    post(&s, "after the backup", 3);
    drop(s);
    Fixture {
        _dir: dir,
        db,
        backup,
    }
}

fn post(s: &SqliteStore, body: &str, ts: i64) {
    s.post(Seat::new("r", "alice"), body, ts).unwrap();
}

fn bodies(s: &SqliteStore) -> Vec<String> {
    s.tail("r", 0, 20)
        .unwrap()
        .into_iter()
        .map(|m| m.body)
        .collect()
}

fn bodies_at(path: &Path) -> Vec<String> {
    bodies(&SqliteStore::open(path, &key()).unwrap())
}

impl Fixture {
    fn restore(&self) -> Result<()> {
        restore_backup(&self.db, &self.backup, &key(), &|_| {}).map(drop)
    }

    fn refused(&self) -> String {
        let said = self
            .restore()
            .expect_err("restored under a live connection")
            .to_string();
        assert!(!sidecar(&self.db, ".before-restore").exists(), "{said}");
        assert!(!sidecar(&self.db, ".restoring").exists(), "{said}");
        said
    }
}

#[test]
fn a_restore_is_refused_while_an_idle_connection_has_the_store_open() {
    let f = fixture("idle");
    let held = SqliteStore::open(&f.db, &key()).unwrap();
    let said = f.refused();
    assert!(said.contains("has the store open"), "{said}");
    assert!(said.contains("nothing was restored"), "{said}");
    // the holder is still on the store that is at the path
    post(&held, "after the refusal", 4);
    assert_eq!(
        bodies_at(&f.db),
        ["before", "after the backup", "after the refusal"]
    );
    drop(held);
    f.restore().unwrap();
    assert_eq!(bodies_at(&f.db), ["before"]);
    assert_eq!(
        bodies_at(&sidecar(&f.db, ".before-restore")),
        ["before", "after the backup", "after the refusal"]
    );
}

/// A backup is in rollback-journal mode, so the first holder of a restored store is the one that switched it back.
#[test]
fn a_restore_is_refused_while_the_holder_of_a_restored_store_is_open() {
    let f = fixture("again");
    f.restore().unwrap();
    let held = SqliteStore::open(&f.db, &key()).unwrap();
    f.restore()
        .expect_err("restored under the holder of a restored store");
    post(&held, "kept", 5);
    assert_eq!(bodies_at(&f.db), ["before", "kept"]);
}

#[test]
fn a_restore_is_refused_while_a_reader_blocks_the_checkpoint_and_no_commit_is_lost() {
    let f = fixture("reader");
    crate::store::sqlcipher_ready();
    let reader = Connection::open(&f.db).unwrap();
    reader
        .pragma_update(None, "key", key().sqlcipher_pragma().as_str())
        .unwrap();
    reader.execute_batch("BEGIN").unwrap();
    reader
        .query_row("SELECT count(*) FROM sqlite_master", [], |r| {
            r.get::<_, i64>(0)
        })
        .unwrap();
    let writer = SqliteStore::open(&f.db, &key()).unwrap();
    post(&writer, "only in the log", 4);
    drop(writer);
    f.refused();
    assert!(sidecar(&f.db, "-wal").exists(), "the log was removed");
    drop(reader);
    assert_eq!(
        bodies_at(&f.db),
        ["before", "after the backup", "only in the log"]
    );
}

#[test]
fn a_restore_goes_ahead_when_the_other_connection_closes_while_it_waits() {
    let f = fixture("closes");
    let held = SqliteStore::open(&f.db, &key()).unwrap();
    let closer = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(60));
        drop(held);
    });
    f.restore().unwrap();
    closer.join().unwrap();
    assert_eq!(bodies_at(&f.db), ["before"]);
}

#[test]
fn a_restore_is_refused_when_a_log_is_left_beside_a_missing_store() {
    for ext in ["-wal", "-journal"] {
        let f = fixture("orphan");
        std::fs::remove_file(&f.db).unwrap();
        let left = sidecar(&f.db, ext);
        std::fs::write(&left, vec![1u8; 4096]).unwrap();
        let said = f.refused();
        assert!(said.contains("nothing was restored"), "{said}");
        assert!(!f.db.exists());
        assert_eq!(std::fs::read(&left).unwrap(), vec![1u8; 4096]);
    }
}

#[test]
fn a_restore_where_there_is_no_store_puts_the_backup_in_place() {
    let f = fixture("none");
    std::fs::remove_file(&f.db).unwrap();
    f.restore().unwrap();
    assert_eq!(bodies_at(&f.db), ["before"]);
}

const HOLDER_DIR: &str = "KLATCH_TEST_RESTORE_HOLDER";

/// The other process of the tests below: it opens the store, commits, says so and then holds the store until it is
/// killed or its standard input closes. It never closes the store, it only ever dies with it open.
#[test]
fn the_other_process_that_holds_the_store() {
    let Some(db) = std::env::var_os(HOLDER_DIR) else {
        return;
    };
    let s = SqliteStore::open(Path::new(&db), &key()).unwrap();
    post(&s, "from the other process", 4);
    println!("\nholding");
    let mut line = String::new();
    let _ = std::io::stdin().read_line(&mut line);
    // `exit` runs no destructor, so `s` is not closed (#2589)
    std::process::exit(0);
}

/// Start that process on the store at `db` and return once it holds the store.
pub(super) fn another_process_holding(db: &Path) -> std::process::Child {
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "store::encrypt::restore_tests::the_other_process_that_holds_the_store",
            "--test-threads=1",
            "--nocapture",
        ])
        .env(HOLDER_DIR, db)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap()).lines();
    assert!(
        out.any(|l| l.unwrap() == "holding"),
        "the holder never opened the store"
    );
    child
}

const TAKER_DB: &str = "KLATCH_TEST_RESTORE_TAKER";

/// The other process of `another_process_is_refused`: it asks for the lock on a damaged store and must not get it.
#[test]
fn the_other_process_that_asks_for_the_damaged_store() {
    let Some(db) = std::env::var_os(TAKER_DB) else {
        return;
    };
    let said = hold_damaged_alone(Path::new(&db))
        .map(drop)
        .expect_err("got the lock")
        .to_string();
    assert!(said.contains("has the store open"), "{said}");
}

/// Whether a second process is refused the lock on the damaged store at `db`.
pub(super) fn another_process_is_refused(db: &Path) -> bool {
    let out = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "store::encrypt::restore_tests::the_other_process_that_asks_for_the_damaged_store",
        ])
        .env(TAKER_DB, db)
        .output()
        .unwrap();
    out.status.success() && String::from_utf8_lossy(&out.stdout).contains("1 passed")
}

/// The holder stands for a process that dies, so however its input ends it must leave the store and its log as they
/// are. `Child::wait` closes the input, and on macOS a killed process with several threads can still run after
/// `kill` returned: a holder that closed the store then folded its log in and removed it (#2589).
#[test]
fn a_holder_whose_input_ends_does_not_close_the_store() {
    let f = fixture("holder-input");
    let mut child = another_process_holding(&f.db);
    let on_disk = || {
        (
            std::fs::read(&f.db).unwrap(),
            std::fs::read(sidecar(&f.db, "-wal")).ok(),
        )
    };
    let held = on_disk();
    drop(child.stdin.take());
    assert!(child.wait().unwrap().success());
    assert!(on_disk() == held, "the holder closed the store as it left");
}

/// Another process, as a server or `klatch wait` is: the restore is refused while it lives. Once it was killed its
/// log is still on disk with nobody holding it, and the restore folds that in before it keeps the store aside.
#[test]
fn a_restore_is_refused_while_another_process_has_the_store_open() {
    let f = fixture("process");
    let mut child = another_process_holding(&f.db);
    let refused = f.restore();
    child.kill().unwrap();
    child.wait().unwrap();
    refused.expect_err("restored under another process");
    assert!(!sidecar(&f.db, ".before-restore").exists());
    assert!(sidecar(&f.db, "-wal").exists(), "no log left by the kill");
    f.restore().unwrap();
    assert_eq!(bodies_at(&f.db), ["before"]);
    assert_eq!(
        bodies_at(&sidecar(&f.db, ".before-restore")),
        ["before", "after the backup", "from the other process"]
    );
}

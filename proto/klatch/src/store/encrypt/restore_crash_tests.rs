//! A restore that dies, or is run again, never costs a store it kept (#2366). The store's name always holds a store,
//! so no command can make an empty one in the gap, and no restore removes the copy an earlier one kept.

use super::*;
use crate::store::areas::*;
use crate::store::{Seat, SqliteStore, insecure_test_key as key};
use std::process::Command;

struct Fixture {
    dir: crate::store::test_dir::TestDir,
    db: PathBuf,
    backup: PathBuf,
}

/// A store with one backed up message and one that only the current store has.
fn fixture(tag: &str) -> Fixture {
    let dir = crate::store::test_dir::TestDir::new(&format!("restore-crash-{tag}"));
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

const ORIGINAL: [&str; 2] = ["before", "after the backup"];

impl Fixture {
    fn restore(&self) -> Result<Replaced> {
        restore_backup(&self.db, &self.backup, &key(), &|_| {})
    }

    fn kept(&self, suffix: &str) -> PathBuf {
        sidecar(&self.db, &format!(".before-restore{suffix}"))
    }

    fn names(&self) -> Vec<String> {
        let mut all: Vec<String> = std::fs::read_dir(self.dir.join("."))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        all.sort();
        all
    }

    /// Run a restore in another process that dies in the instant before the backup takes the store's name.
    fn restore_and_die(&self) {
        let out = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "store::encrypt::restore_crash_tests::the_other_process_that_dies_restoring",
                "--test-threads=1",
            ])
            .env(DIES_IN, self.dir.join("."))
            .output()
            .unwrap();
        assert!(!out.status.success(), "the restore did not die");
        assert!(
            sidecar(&self.db, ".restoring").exists(),
            "it died somewhere else: {}",
            String::from_utf8_lossy(&out.stdout)
        );
    }
}

const DIES_IN: &str = "KLATCH_TEST_RESTORE_DIES_IN";

#[test]
fn the_other_process_that_dies_restoring() {
    let Some(dir) = std::env::var_os(DIES_IN) else {
        return;
    };
    let dir = PathBuf::from(dir);
    before_swap::set(|| std::process::abort());
    let _ = restore_backup(
        &dir.join("rooms.db"),
        &dir.join("backup.db"),
        &key(),
        &|_| {},
    );
}

#[test]
fn a_restore_that_dies_before_the_swap_leaves_the_store_at_its_name() {
    let f = fixture("dies");
    f.restore_and_die();
    assert!(f.db.exists(), "no store at the path: {:?}", f.names());
    assert_eq!(bodies_at(&f.db), ORIGINAL);
}

/// The ticket's scenario: die, run any command (an open creates a missing store), restore again.
#[test]
fn a_restore_run_again_after_dying_keeps_the_original_store() {
    let f = fixture("again");
    f.restore_and_die();
    let s = SqliteStore::open(&f.db, &key()).unwrap();
    s.join("r", "alice", 4).unwrap();
    post(&s, "after the crash", 5);
    drop(s);
    assert_eq!(f.restore().unwrap(), Replaced::Kept(f.kept("")));
    assert_eq!(bodies_at(&f.db), ["before"]);
    assert_eq!(
        bodies_at(&f.kept("")),
        ["before", "after the backup", "after the crash"]
    );
    // the second name the dead restore gave the store is reused, not counted as another copy
    assert!(!f.kept("-2").exists(), "{:?}", f.names());
}

/// A restore run again because the first one gave no answer (it died after the swap), or a second restore of another
/// backup: the copy of the store from before the first one stays.
#[test]
fn a_later_restore_keeps_what_an_earlier_one_kept() {
    let f = fixture("later");
    f.restore().unwrap();
    assert_eq!(f.restore().unwrap(), Replaced::Kept(f.kept("-2")));
    assert_eq!(f.restore().unwrap(), Replaced::Kept(f.kept("-3")));
    assert_eq!(bodies_at(&f.kept("")), ORIGINAL);
    assert_eq!(bodies_at(&f.kept("-2")), ["before"]);
    assert_eq!(bodies_at(&f.db), ["before"]);
}

/// Putting the kept copy back, which is how a restore is undone, removes neither store.
#[test]
fn restoring_the_kept_copy_keeps_it_and_the_store_it_replaces() {
    let f = fixture("undo");
    f.restore().unwrap();
    restore_backup(&f.db, &f.kept(""), &key(), &|_| {}).unwrap();
    assert_eq!(bodies_at(&f.db), ORIGINAL);
    assert_eq!(bodies_at(&f.kept("")), ORIGINAL);
    assert_eq!(bodies_at(&f.kept("-2")), ["before"]);
}

#[test]
fn a_restore_whose_swap_fails_leaves_the_store_and_no_new_name() {
    let f = fixture("fails");
    f.restore().unwrap();
    let s = SqliteStore::open(&f.db, &key()).unwrap();
    post(&s, "since", 4);
    drop(s);
    let restoring = sidecar(&f.db, ".restoring");
    before_swap::set(move || std::fs::remove_file(&restoring).unwrap());
    let said = f.restore().expect_err("nothing to put in place");
    assert!(
        said.to_string().contains("putting the backup in place"),
        "{said}"
    );
    assert_eq!(bodies_at(&f.db), ["before", "since"]);
    assert_eq!(bodies_at(&f.kept("")), ORIGINAL);
    assert!(!f.kept("-2").exists(), "{:?}", f.names());
}

/// A name with a log of its own beside it is taken: the log would be applied to the store kept there.
#[test]
fn a_name_with_a_log_left_beside_it_is_not_used() {
    for ext in ["-wal", "-shm", "-journal"] {
        let f = fixture("stray");
        let stray = sidecar(&f.kept(""), ext);
        std::fs::write(&stray, "someone's").unwrap();
        assert_eq!(f.restore().unwrap(), Replaced::Kept(f.kept("-2")), "{ext}");
        assert_eq!(std::fs::read(&stray).unwrap(), b"someone's", "{ext}");
    }
}

#[test]
fn a_restore_is_refused_when_every_name_for_a_kept_copy_is_taken() {
    let f = fixture("full");
    std::fs::write(f.kept(""), "1").unwrap();
    for n in 2..=KEPT_COPIES {
        std::fs::write(f.kept(&format!("-{n}")), "n").unwrap();
    }
    let said = f.restore().expect_err("no name left").to_string();
    assert!(said.contains("nothing was restored"), "{said}");
    assert_eq!(bodies_at(&f.db), ORIGINAL);
    assert_eq!(std::fs::read(f.kept("")).unwrap(), b"1");
    assert!(!sidecar(&f.db, ".restoring").exists());
}

/// The copy's contents are on disk before it takes the store's name, and the name is flushed after (#2568).
#[test]
fn the_copy_is_flushed_before_the_rename_and_the_directory_after() {
    for onto_nothing in [false, true] {
        let f = fixture(if onto_nothing {
            "flush-nothing"
        } else {
            "flush"
        });
        if onto_nothing {
            std::fs::remove_file(&f.db).unwrap();
        }
        let restoring = sidecar(&f.db, ".restoring");
        synced::clear();
        before_swap::set(move || {
            assert!(
                synced::files().contains(&restoring),
                "the copy was not flushed before the rename: {:?}",
                synced::files()
            );
            assert_eq!(synced::dirs(), 1, "names flushed before the swap only once");
        });
        if onto_nothing {
            restore_backup_onto_nothing(
                &f.db,
                &f.backup,
                &key(),
                &|| Ok(()),
                &|| {},
                &|| Ok(()),
                &|_| {},
            )
            .unwrap();
        } else {
            f.restore().unwrap();
        }
        assert!(
            synced::dirs() >= 2,
            "the directory was not flushed after the rename"
        );
        assert_eq!(bodies_at(&f.db), ["before"]);
    }
}

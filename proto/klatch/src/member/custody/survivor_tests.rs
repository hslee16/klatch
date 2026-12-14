//! Tests for the branches of key custody that a mutation run found unpinned (#724, from #407): restoring a recovery
//! code, finishing a crashed rotation, where key files live, and the label key commands. They use temporary homes
//! only. A function that reads the key directory from the environment (`restore_key`, the label commands,
//! `state_dir`) runs in a child process of the test binary with its own `HOME`, `XDG_STATE_HOME` and `KLATCH_KEY_DIR`,
//! so no test reaches the Keychain or the real store, whatever the caller's environment is.

use super::*;
use crate::keys::FileKeys;
use std::process::Command;

const NAME: &str = "store-test";

fn scratch(tag: &str) -> crate::store::test_dir::TestDir {
    crate::store::test_dir::TestDir::new(&format!("survivor-{tag}"))
}

fn file_home(d: &Path) -> KeyHome {
    KeyHome {
        source: Box::new(FileKeys::new(&d.join("keys"))),
        name: NAME.into(),
        warning: None,
    }
}

fn same(a: &Key, b: &Key) -> bool {
    a == b
}

/// Run the test `name` of this module in a child process whose environment is exactly the one given.
fn in_child(name: &str, dir: &Path, extra: &[(&str, &str)]) {
    in_child_without(name, dir, extra, &[]);
}

/// Like `in_child`, with the variables in `unset` removed from the environment after the defaults and `extra`.
fn in_child_without(name: &str, dir: &Path, extra: &[(&str, &str)], unset: &[&str]) {
    let mut cmd = Command::new(std::env::current_exe().unwrap());
    cmd.args([
        "--exact",
        &format!("member::custody::survivor_tests::{name}"),
        "--test-threads=1",
    ])
    .env_clear()
    // the working directory is the scratch one, so a file made in "the current directory" is found there
    .current_dir(dir)
    .env("KLATCH_SURVIVOR_DIR", dir)
    .env("KLATCH_KEY_DIR", dir.join("keys"))
    .env("HOME", dir.join("home"))
    .env("TMPDIR", std::env::temp_dir());
    for (k, v) in extra {
        cmd.env(k, v);
    }
    for k in unset {
        cmd.env_remove(k);
    }
    let out = cmd.output().unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "{name} failed in the child:\n{text}");
    assert!(
        text.contains("test result: ok. 1 passed"),
        "{name} did not run in the child:\n{text}"
    );
}

/// The directory a child test was given; `None` in the parent, where the child tests do nothing.
fn child_dir() -> Option<PathBuf> {
    std::env::var_os("KLATCH_SURVIVOR_DIR").map(PathBuf::from)
}

fn rekeyed_but_not_promoted(d: &Path) -> (PathBuf, Key, Key) {
    let db = d.join("klatch.db");
    let kh = file_home(d);
    let store = open_store_in(&db, &kh).unwrap();
    let old = kh.source.get(NAME).unwrap().unwrap();
    let new = Key::generate().unwrap();
    kh.source.put(&next_name(NAME), &new).unwrap();
    store.rekey(&new).unwrap();
    drop(store);
    (db, old, new)
}

#[test]
fn a_file_with_no_bytes_is_not_data_and_one_byte_is() {
    let d = scratch("has-data");
    let db = d.join("klatch.db");
    assert!(!has_data(&db), "a missing file has data");
    std::fs::write(&db, b"").unwrap();
    assert!(!has_data(&db), "an empty file has data");
    std::fs::write(&db, b"x").unwrap();
    assert!(has_data(&db));
}

#[test]
fn an_empty_store_file_gets_a_key_and_opens_instead_of_being_called_lost() {
    let d = scratch("empty-db");
    let db = d.join("klatch.db");
    std::fs::write(&db, b"").unwrap();
    let kh = file_home(&d);
    open_store_in(&db, &kh).expect("an empty file is a store that was never written");
    assert!(kh.source.get(NAME).unwrap().is_some());
}

#[test]
fn a_key_opens_a_store_only_when_it_is_missing_empty_plaintext_or_really_opened_by_it() {
    let d = scratch("opens-existing");
    let db = d.join("klatch.db");
    let kh = file_home(&d);
    let right = Key::generate().unwrap();
    assert!(
        opens_existing_store(&db, &right),
        "no store yet is nothing to contradict"
    );
    let _ = std::fs::remove_file(&db);
    std::fs::write(
        &db,
        b"SQLite format 3\0 and the rest of a plaintext database",
    )
    .unwrap();
    assert!(
        opens_existing_store(&db, &right),
        "a plaintext database is converted, not refused"
    );
    std::fs::remove_file(&db).unwrap();
    drop(SqliteStore::open(&db, &right).unwrap());
    assert!(opens_existing_store(&db, &right));
    let wrong = Key::generate().unwrap();
    assert!(
        !opens_existing_store(&db, &wrong),
        "a key that does not open the encrypted store was accepted"
    );
    let _ = kh;
}

#[test]
fn the_directory_lock_is_taken_only_where_the_store_directory_exists() {
    let d = scratch("lock-dir");
    assert!(lock_store_dir(&d.join("klatch.db")).unwrap().is_some());
    let missing = d.join("not-yet").join("klatch.db");
    assert!(lock_store_dir(&missing).unwrap().is_none());
    assert!(!d.join("not-yet").exists(), "the lock made the directory");
}

#[test]
fn opening_beside_a_rotation_in_a_directory_that_does_not_exist_skips_the_directory_lock() {
    let d = scratch("beside-missing");
    let db = d.join("fresh").join("klatch.db");
    let key = Key::generate().unwrap();
    // there is nothing to lock, so the failure is the database's own, not a failed attempt to lock a directory
    let err = open_beside_rotation(&db, &file_home(&d), key)
        .err()
        .expect("sqlite does not make a directory")
        .to_string();
    assert!(!err.contains("store directory"), "{err}");
    assert!(err.contains("unable to open"), "{err}");
}

#[test]
fn a_rotation_that_died_after_the_store_was_rekeyed_is_finished_by_the_next_open() {
    let d = scratch("crashed");
    let (db, old, new) = rekeyed_but_not_promoted(&d);
    let kh = file_home(&d);
    assert!(same(&kh.source.get(NAME).unwrap().unwrap(), &old));
    open_store_in(&db, &kh).expect("the repair opens the store with the second key");
    assert!(
        same(&kh.source.get(NAME).unwrap().unwrap(), &new),
        "the second key was not promoted"
    );
    assert!(
        kh.source.get(&next_name(NAME)).unwrap().is_none(),
        "the second key was left behind"
    );
}

#[test]
fn a_second_key_equal_to_the_current_one_never_repairs_anything_and_is_left_alone() {
    let d = scratch("next-equal");
    let db = d.join("klatch.db");
    let kh = file_home(&d);
    drop(open_store_in(&db, &kh).unwrap());
    let current = kh.source.get(NAME).unwrap().unwrap();
    kh.source.put(&next_name(NAME), &current).unwrap();
    // a store that opens with neither key: the repair must not run on a leftover equal to the key in use
    let other = Key::generate().unwrap();
    let broken = d.join("other.db");
    drop(SqliteStore::open(&broken, &other).unwrap());
    assert!(open_keyed(&broken, &kh, current).is_err());
    assert!(
        kh.source.get(&next_name(NAME)).unwrap().is_some(),
        "the leftover was deleted by a repair that did not happen"
    );
}

#[test]
fn rotating_again_after_a_crash_before_the_store_was_rekeyed_reuses_the_stored_second_key() {
    let d = scratch("rot-resume");
    let db = d.join("klatch.db");
    let kh = file_home(&d);
    drop(open_store_in(&db, &kh).unwrap());
    let stored = Key::generate().unwrap();
    kh.source.put(&next_name(NAME), &stored).unwrap();
    let new = rotate_key_in(&db, &kh).unwrap();
    assert!(same(&new, &stored), "a fresh key replaced the stored one");
    assert!(same(&kh.source.get(NAME).unwrap().unwrap(), &stored));
    drop(open_store_in(&db, &kh).unwrap());
}

#[test]
fn a_second_key_equal_to_the_current_one_is_not_rotated_to_again() {
    let d = scratch("rot-equal");
    let db = d.join("klatch.db");
    let kh = file_home(&d);
    drop(open_store_in(&db, &kh).unwrap());
    let old = kh.source.get(NAME).unwrap().unwrap();
    kh.source.put(&next_name(NAME), &old).unwrap();
    let new = rotate_key_in(&db, &kh).unwrap();
    assert!(!same(&new, &old), "the rotation kept the same key");
    assert!(same(&kh.source.get(NAME).unwrap().unwrap(), &new));
    assert!(kh.source.get(&next_name(NAME)).unwrap().is_none());
    drop(open_store_in(&db, &kh).unwrap());
}

#[test]
fn state_dir_follows_xdg_state_home_then_home_and_never_the_working_directory() {
    let d = scratch("state-dir");
    let home = d.join("home");
    let xdg = d.join("xdg");
    in_child(
        "child_state_dir",
        &d,
        &[(
            "KLATCH_EXPECT_STATE",
            home.join(".local/state/klatch/keys").to_str().unwrap(),
        )],
    );
    in_child(
        "child_state_dir",
        &d,
        &[
            ("XDG_STATE_HOME", xdg.to_str().unwrap()),
            (
                "KLATCH_EXPECT_STATE",
                xdg.join("klatch/keys").to_str().unwrap(),
            ),
        ],
    );
}

#[test]
fn an_empty_or_relative_xdg_state_home_is_ignored_and_home_decides() {
    // the XDG rule: a value that is empty or not an absolute path is ignored. Used as it was, the key file went to
    // `<working directory>/klatch/keys`, a different place for every hook and perhaps a repository (#2251)
    let d = scratch("state-dir-xdg-bad");
    let expect = d.join("home").join(".local/state/klatch/keys");
    for xdg in ["", "relative/state", ".", "~/state"] {
        in_child(
            "child_state_dir",
            &d,
            &[
                ("XDG_STATE_HOME", xdg),
                ("KLATCH_EXPECT_STATE", expect.to_str().unwrap()),
            ],
        );
    }
}

#[test]
fn with_no_absolute_base_there_is_no_state_dir_and_never_the_working_directory() {
    let d = scratch("state-dir-none");
    for home in [Some(""), Some("relative/home"), Some("."), None] {
        for xdg in [None, Some(""), Some("relative/state")] {
            let mut extra = Vec::new();
            // as a user gets it: no KLATCH_KEY_DIR, which these children otherwise always have
            let mut unset = vec!["KLATCH_KEY_DIR"];
            match home {
                Some(h) => extra.push(("HOME", h)),
                None => unset.push("HOME"),
            }
            match xdg {
                Some(x) => extra.push(("XDG_STATE_HOME", x)),
                None => unset.push("XDG_STATE_HOME"),
            }
            in_child_without("child_state_dir_refused", &d, &extra, &unset);
        }
    }
}

#[test]
fn child_state_dir_refused() {
    let Some(_) = child_dir() else { return };
    let why = state_dir().expect_err("a state directory was found with no absolute base");
    assert!(
        why.contains("no place for the key file") && why.contains("KLATCH_KEY_DIR"),
        "{why}"
    );
    // end to end, with no keystore consulted: every call says why and nothing is made in the working directory (the
    // child's PATH is empty, so no `secret-tool` can answer on Linux either; macOS never reaches the Keychain)
    let child_dir = child_dir().unwrap();
    let db = child_dir.join("klatch.db");
    let kh = key_home(&db);
    let err = kh.source.get(&kh.name).unwrap_err().to_string();
    assert!(err.contains("no place for the key file"), "{err}");
    let put = kh.source.put(&kh.name, &Key::generate().unwrap());
    assert!(put.is_err());
    let cwd = std::env::current_dir().unwrap();
    assert!(
        !cwd.join("klatch").exists(),
        "a key directory was made in {cwd:?}"
    );
}

#[test]
fn child_state_dir() {
    let Some(_) = child_dir() else { return };
    let expect = PathBuf::from(std::env::var_os("KLATCH_EXPECT_STATE").unwrap());
    assert_eq!(state_dir().unwrap(), expect);
    assert!(state_dir().unwrap().is_absolute());
}

#[test]
fn restoring_a_code_that_does_not_open_the_store_changes_nothing_and_refuses() {
    let d = scratch("restore");
    in_child("child_restore_key", &d, &[]);
}

#[test]
fn child_restore_key() {
    let Some(d) = child_dir() else { return };
    let db = d.join("klatch.db");
    drop(open_store(&db).unwrap());
    let good = current_key(&db).unwrap().unwrap();
    let wrong = Key::generate().unwrap();
    let err = restore_key(&db, &wrong).unwrap_err().to_string();
    assert!(err.contains("does not open this store"), "{err}");
    assert!(
        same(&current_key(&db).unwrap().unwrap(), &good),
        "a refused restore changed the key"
    );
    // the right key, already in place, is fine
    restore_key(&db, &good).unwrap();
    // a key that was lost is put back by its code
    let kh = key_home(&db);
    kh.source.delete(&kh.name).unwrap();
    assert!(current_key(&db).unwrap().is_none());
    restore_key(&db, &good).unwrap();
    assert!(same(&current_key(&db).unwrap().unwrap(), &good));
    // a different key already in the keystore is never replaced
    let other = Key::generate().unwrap();
    kh.source.put(&kh.name, &other).unwrap();
    let err = restore_key(&db, &good).unwrap_err().to_string();
    assert!(err.contains("already has a different key"), "{err}");
    assert!(same(&current_key(&db).unwrap().unwrap(), &other));
    // with no store yet there is nothing to contradict
    let fresh = d.join("fresh").join("klatch.db");
    std::fs::create_dir_all(fresh.parent().unwrap()).unwrap();
    let kh2 = key_home(&fresh);
    restore_key(&fresh, &wrong).unwrap();
    assert!(same(&kh2.source.get(&kh2.name).unwrap().unwrap(), &wrong));
}

#[test]
fn the_label_key_commands_make_show_load_and_restore_the_key_of_a_sealed_label() {
    let d = scratch("labels");
    in_child("child_label_keys", &d, &[]);
}

#[test]
fn child_label_keys() {
    let Some(d) = child_dir() else { return };
    let db = d.join("klatch.db");
    assert!(label_key(&db, "private").unwrap().is_none());
    assert!(ensure_label_key(&db, "private").unwrap(), "no key was made");
    assert!(
        !ensure_label_key(&db, "private").unwrap(),
        "a second call made another key"
    );
    let made = label_key(&db, "private")
        .unwrap()
        .expect("the key is shown");
    let ring = label_ring(&db, &["private".to_string(), "secret".to_string()]).unwrap();
    assert_eq!(ring.labels(), vec!["private"]);
    assert!(same(ring.get("private").unwrap(), &made));
    // restoring the same key is fine, a different key over an existing one is refused, a missing one is put back
    restore_label_key(&db, "private", &made).unwrap();
    let other = Key::generate().unwrap();
    let err = restore_label_key(&db, "private", &other)
        .unwrap_err()
        .to_string();
    assert!(err.contains("already has a different key"), "{err}");
    assert!(same(&label_key(&db, "private").unwrap().unwrap(), &made));
    // a label with nothing sealed takes no code (#2368); one that was lost comes back when it opens a sealed text
    restore_label_key(&db, "secret", &other).unwrap_err();
    assert!(label_key(&db, "secret").unwrap().is_none());
    assert!(ensure_label_key(&db, "secret").unwrap());
    let second = label_key(&db, "secret").unwrap().unwrap();
    {
        use crate::store::areas::*;
        let store = open_store(&db).unwrap();
        store.set_label_keys(label_ring(&db, &["secret".to_string()]).unwrap());
        store.join("r", "alice", 1).unwrap();
        store.policy_set("sealed:secret", Some("1"), 1).unwrap();
        let msg = crate::store::NewMessage::new(
            ("r", "alice"),
            crate::domain::Attribution::Unattributed,
            "secret",
            "words",
        );
        store.post_as(&msg, 2).unwrap();
    }
    let kh = key_home(&db);
    kh.source
        .delete(&crate::keys::label_key_name(&kh.name, "secret"))
        .unwrap();
    restore_label_key(&db, "secret", &second).unwrap();
    assert!(same(&label_key(&db, "secret").unwrap().unwrap(), &second));
    let ring = label_ring(&db, &["private".to_string(), "secret".to_string()]).unwrap();
    assert_eq!(ring.labels(), vec!["private", "secret"]);
}

/// A handle on an in-memory keystore that a test keeps, so it can look inside what a `FileFirst` was given as the
/// older keystore of an install that predates the key file (the login Keychain on macOS). Never the real Keychain.
struct SharedOlder(std::rc::Rc<crate::keys::MemoryKeys>);

impl KeySource for SharedOlder {
    fn get(&self, name: &str) -> Result<Option<Key>, crate::keys::Error> {
        self.0.get(name)
    }
    fn put(&self, name: &str, key: &Key) -> Result<(), crate::keys::Error> {
        self.0.put(name, key)
    }
    fn delete(&self, name: &str) -> Result<(), crate::keys::Error> {
        self.0.delete(name)
    }
    fn describe(&self) -> &'static str {
        "older keystore"
    }
}

/// A key file home over `older`, as `default_source` makes on macOS.
fn file_first_home(d: &Path, older: &std::rc::Rc<crate::keys::MemoryKeys>) -> KeyHome {
    KeyHome {
        source: Box::new(crate::keys::FileFirst::new(
            FileKeys::new(&d.join("keys")),
            Box::new(SharedOlder(older.clone())),
        )),
        name: NAME.into(),
        warning: None,
    }
}

#[test]
fn rotating_removes_the_old_key_from_the_older_keystore_of_an_install_that_predates_the_key_file() {
    let d = scratch("rot-older");
    let db = d.join("klatch.db");
    let older = std::rc::Rc::new(crate::keys::MemoryKeys::default());
    // an install from before the key file: the store key is only in the older keystore
    let old = Key::generate().unwrap();
    older.put(NAME, &old).unwrap();
    let kh = file_first_home(&d, &older);
    // the store file of that install, which a key beside no store would otherwise be refused for (#2856)
    std::fs::File::create(&db).unwrap();
    drop(open_store_in(&db, &kh).unwrap());
    assert!(same(&kh.source.get(NAME).unwrap().unwrap(), &old));
    let new = rotate_key_in(&db, &kh).unwrap();
    assert!(!same(&new, &old));
    assert!(
        older.get(NAME).unwrap().is_none(),
        "the revoked key is still in the older keystore"
    );
    // so it cannot come back: with the key file gone, nothing answers for the store key
    std::fs::remove_dir_all(d.join("keys")).unwrap();
    assert!(kh.source.get(NAME).unwrap().is_none());
}

/// An older keystore that is stuck: it cannot be asked to remove anything.
struct StuckOlder;

impl KeySource for StuckOlder {
    fn get(&self, _name: &str) -> Result<Option<Key>, crate::keys::Error> {
        Ok(None)
    }
    fn put(&self, _name: &str, _key: &Key) -> Result<(), crate::keys::Error> {
        Ok(())
    }
    fn delete(&self, _name: &str) -> Result<(), crate::keys::Error> {
        Err(crate::keys::Error::Store("keychain: timed out".into()))
    }
    fn describe(&self) -> &'static str {
        "stuck"
    }
}

#[test]
fn a_stuck_older_keystore_does_not_undo_a_rotation_that_has_happened() {
    let d = scratch("rot-stuck");
    let db = d.join("klatch.db");
    let kh = KeyHome {
        source: Box::new(crate::keys::FileFirst::new(
            FileKeys::new(&d.join("keys")),
            Box::new(StuckOlder),
        )),
        name: NAME.into(),
        warning: None,
    };
    drop(open_store_in(&db, &kh).unwrap());
    let new = rotate_key_in(&db, &kh).unwrap();
    assert!(same(&kh.source.get(NAME).unwrap().unwrap(), &new));
    drop(open_store_in(&db, &kh).unwrap());
}

#[test]
fn a_key_proves_an_encrypted_store_only_when_it_really_opens_one() {
    let d = scratch("opens-encrypted");
    let db = d.join("klatch.db");
    let right = Key::generate().unwrap();
    assert!(!opens_encrypted_store(&db, &right), "a missing store");
    std::fs::write(&db, b"").unwrap();
    assert!(!opens_encrypted_store(&db, &right), "an empty file");
    std::fs::write(
        &db,
        b"SQLite format 3\0 and the rest of a plaintext database",
    )
    .unwrap();
    assert!(!opens_encrypted_store(&db, &right), "a plaintext database");
    std::fs::remove_file(&db).unwrap();
    drop(SqliteStore::open(&db, &right).unwrap());
    assert!(opens_encrypted_store(&db, &right));
    let wrong = Key::generate().unwrap();
    assert!(
        !opens_encrypted_store(&db, &wrong),
        "a key that does not open the store"
    );
}

#[test]
fn a_backup_never_overwrites_an_earlier_one_made_in_the_same_second() {
    let d = scratch("backup-collision");
    let db = d.join("klatch.db");
    std::fs::write(&db, b"SQLite format 3\0 the plaintext original").unwrap();
    // the names are `<db>.plaintext-backup-<unix seconds>-<n>`: take slot 0 for the seconds around now, so the
    // call meets a collision whichever second it runs in
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let slot = |stamp: u64, n: u32| d.join(format!("klatch.db.plaintext-backup-{stamp}-{n}"));
    for stamp in now - 1..=now + 2 {
        std::fs::write(slot(stamp, 0), b"an earlier backup").unwrap();
    }
    backup_before_migration(&db).expect("a taken name is skipped, not an error");
    for stamp in now - 1..=now + 2 {
        assert_eq!(
            std::fs::read(slot(stamp, 0)).unwrap(),
            b"an earlier backup",
            "an earlier backup was overwritten"
        );
    }
    let made = (now - 1..=now + 2)
        .filter(|s| slot(*s, 1).exists())
        .map(|s| std::fs::read(slot(s, 1)).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        made,
        vec![b"SQLite format 3\0 the plaintext original".to_vec()]
    );
}

#[test]
fn a_backup_that_cannot_be_written_says_so_instead_of_trying_other_names() {
    use std::os::unix::fs::PermissionsExt;
    let d = scratch("backup-denied");
    let db = d.join("klatch.db");
    std::fs::write(&db, b"SQLite format 3\0 the plaintext original").unwrap();
    std::fs::set_permissions(&*d, std::fs::Permissions::from_mode(0o500)).unwrap();
    let r = backup_before_migration(&db);
    std::fs::set_permissions(&*d, std::fs::Permissions::from_mode(0o700)).unwrap();
    let msg = r
        .expect_err("a read-only directory takes no backup")
        .to_string();
    assert!(msg.contains("could not make the backup"), "{msg}");
}

/// The old, exact text that #2250 fixed for macOS.
const KEYCHAIN_WARNING: &str = "klatch: the store is under the new key, but the old key could not be removed from the older keystore: delete the login Keychain item (service klatch, account store-test) by hand";

#[test]
fn the_retire_warning_keeps_its_exact_text_for_the_login_keychain() {
    let d = scratch("warn-mac");
    let older = std::rc::Rc::new(crate::keys::MemoryKeys::default());
    let kh = file_first_home(&d, &older);
    assert_eq!(
        retire_failure_warning(kh.source.older_copy_place(), NAME),
        KEYCHAIN_WARNING
    );
}

#[test]
fn the_retire_warning_on_linux_names_the_key_file_and_not_the_keychain() {
    let d = scratch("warn-linux");
    // the shape `default_source` makes on Linux when the bus answers: the Secret Service first, the key file other
    let source = crate::keys::WithOther::new(
        Box::new(crate::keys::MemoryKeys::default()),
        Box::new(FileKeys::new(&d.join("keys"))),
    );
    let text = retire_failure_warning(source.older_copy_place(), NAME);
    assert!(text.contains("key file"), "{text}");
    assert!(!text.contains("Keychain"), "{text}");
    assert!(text.contains(NAME), "{text}");
    assert!(
        !text.contains(d.to_str().unwrap()),
        "a path was echoed: {text}"
    );
}

//! Tests for the custody guards a Linux mutation run of the module found unpinned (#2293). Temporary key files and
//! stores only: no test reaches a keystore or the real store.

use super::*;
use crate::keys::FileKeys;

const NAME: &str = "store-test";

fn scratch(tag: &str) -> crate::store::test_dir::TestDir {
    crate::store::test_dir::TestDir::new(&format!("guard-{tag}"))
}

fn file_home(d: &Path) -> KeyHome {
    KeyHome {
        source: Box::new(FileKeys::new(&d.join("keys"))),
        name: NAME.into(),
        warning: None,
    }
}

#[test]
fn a_broken_key_source_is_still_described_by_its_name() {
    let broken = BrokenKeys("no keystore".into(), "test keystore");
    assert_eq!(broken.describe(), "test keystore");
}

#[test]
fn making_the_key_of_a_new_store_keeps_the_directory_lock_until_the_file_exists() {
    let d = scratch("newkey");
    let kh = file_home(&d);
    let db = d.join("klatch.db");
    let (_, created, lock) = make_key_under_lock(&db, &kh).unwrap();
    assert!(created);
    assert!(
        lock.is_some(),
        "the lock is kept while there is no store file"
    );
    drop(lock);

    // a file that is there already (empty, so no data) is not created fresh, so no lock is handed on
    let other = scratch("oldfile");
    let db = other.join("klatch.db");
    std::fs::write(&db, b"").unwrap();
    let (_, created, lock) = make_key_under_lock(&db, &file_home(&other)).unwrap();
    assert!(created && lock.is_none());
}

#[test]
fn only_a_higher_number_raises_the_kept_one_and_an_unreadable_file_is_left_alone() {
    let d = scratch("raise");
    let file = d.join("k.gen");
    assert!(raises_kept_number(&file, 1).unwrap(), "nothing kept yet");
    std::fs::write(&file, "5\n").unwrap();
    assert!(!raises_kept_number(&file, 4).unwrap());
    assert!(!raises_kept_number(&file, 5).unwrap());
    assert!(raises_kept_number(&file, 6).unwrap());
    // a directory cannot be read as a file, and that is not the same as nothing kept
    assert!(raises_kept_number(&d, 9).is_err());
}

#[test]
fn a_directory_is_the_parent_of_its_own_files_only() {
    let (a, b) = (scratch("parent-a"), scratch("parent-b"));
    let open = std::fs::File::open(&*a).unwrap();
    assert!(is_parent_of(&open, &a.join("k.gen")));
    assert!(!is_parent_of(&open, &b.join("k.gen")));
}

#[test]
fn a_store_that_is_ahead_of_the_kept_number_moves_the_number_up() {
    let d = scratch("ahead");
    let kh = file_home(&d);
    let store =
        SqliteStore::open(&d.join("klatch.db"), &crate::store::insecure_test_key()).unwrap();
    store.raise_generation_to(5).unwrap();
    check_generation(&store, &kh, false).unwrap();
    assert_eq!(outside_generation(&kh), Some(5));
    store.raise_generation_to(7).unwrap();
    check_generation(&store, &kh, false).unwrap();
    assert_eq!(outside_generation(&kh), Some(7));
}

#[test]
fn a_recovery_code_has_nothing_to_check_against_only_for_a_missing_empty_or_plaintext_file() {
    let d = scratch("nothing");
    let db = d.join("klatch.db");
    assert_eq!(
        nothing_to_check_a_code_against(&db),
        Some("there is no store file")
    );
    std::fs::write(&db, b"").unwrap();
    assert_eq!(
        nothing_to_check_a_code_against(&db),
        Some("the file there is empty")
    );
    std::fs::write(&db, b"SQLite format 3\0and the rest of a header").unwrap();
    assert_eq!(
        nothing_to_check_a_code_against(&db),
        Some("the file there is a plaintext database")
    );
    // a path under a file cannot be looked at, which is not the same as no file
    assert_eq!(nothing_to_check_a_code_against(&db.join("inside")), None);
}

#[test]
fn a_label_with_no_sealed_text_gets_no_key_from_a_second_key() {
    let d = scratch("nosealed");
    let kh = file_home(&d);
    let db = d.join("klatch.db");
    drop(open_store_in(&db, &kh).unwrap());
    let name = crate::keys::label_key_name(&kh.name, "secret");
    let second = next_name(&name);
    crate::keys::create(kh.source.as_ref(), &second).unwrap();
    label_rotation::repair_label_key(&db, &kh, "secret");
    assert!(kh.source.get(&name).unwrap().is_none());
    assert!(kh.source.get(&second).unwrap().is_some());
}

#[test]
fn a_second_key_never_replaces_the_labels_key_when_no_sealed_text_says_it_should() {
    let d = scratch("unproven");
    let kh = file_home(&d);
    let db = d.join("klatch.db");
    drop(open_store_in(&db, &kh).unwrap());
    let name = crate::keys::label_key_name(&kh.name, "secret");
    let second = next_name(&name);
    let (main, _) = crate::keys::create(kh.source.as_ref(), &name).unwrap();
    crate::keys::create(kh.source.as_ref(), &second).unwrap();
    label_rotation::repair_label_key(&db, &kh, "secret");
    assert!(kh.source.get(&name).unwrap() == Some(main));
}

/// `recorded_generation` and the consent to an older copy are read from the environment, so they are tried in a child process of the test
/// binary that is given a temporary one and nothing else.
#[test]
fn the_kept_number_is_reported_and_an_older_copy_opens_only_with_consent() {
    if let Some(dir) = std::env::var_os("KLATCH_GUARD_DIR") {
        let dir = PathBuf::from(dir);
        let db = dir.join("klatch.db");
        assert_eq!(recorded_generation(&db), None);
        drop(open_store(&db).unwrap());
        let kh = key_home(&db);
        std::fs::write(generation_file(&kh).unwrap(), "7\n").unwrap();
        assert_eq!(recorded_generation(&db), Some(7));
        // the store is now older than the kept number, and this process was told to accept that
        let store = open_store(&db).unwrap();
        assert_eq!(store.generation().unwrap(), 7);
        return;
    }
    let d = scratch("recorded");
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "member::custody::guard_tests::the_kept_number_is_reported_and_an_older_copy_opens_only_with_consent",
        ])
        .env_clear()
        .env("KLATCH_GUARD_DIR", &*d)
        .env(ACCEPT_ROLLBACK_ENV, "1")
        .env("KLATCH_KEY_DIR", d.join("keys"))
        .env("HOME", d.join("home"))
        .env("TMPDIR", std::env::temp_dir())
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        out.status.success() && text.contains("1 passed"),
        "{text}{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

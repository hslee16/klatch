//! `admin recover --label` installs a code only after it opened a sealed text of that label (#2368). Temporary key
//! directories only; no keystore is touched.

use super::label_recovery::restore_label_key_in;
use super::label_rotation::{Step, rotate_label_key_in};
use super::*;
use crate::domain::Attribution;
use crate::keys::{FileKeys, label_key_name};
use crate::store::NewMessage;
use crate::store::areas::*;

const NAME: &str = "store-test";
const LABEL: &str = "secret";

fn scratch(tag: &str) -> crate::store::test_dir::TestDir {
    crate::store::test_dir::TestDir::new(&format!("labelrec-{tag}"))
}

fn file_home(d: &Path) -> KeyHome {
    KeyHome {
        source: Box::new(FileKeys::new(&d.join("keys"))),
        name: NAME.into(),
        warning: None,
    }
}

fn label_name() -> String {
    label_key_name(NAME, LABEL)
}

fn held(kh: &KeyHome) -> Option<Key> {
    kh.source.get(&label_name()).unwrap()
}

fn store_key_of(kh: &KeyHome) -> Key {
    kh.source.get(NAME).unwrap().unwrap()
}

/// What a test's store holds under the sealed label.
#[derive(Clone, Copy, PartialEq)]
enum Holds {
    Nothing,
    Live,
    ArchivedOnly,
}

/// A store in `d` with the label sealed and its key in place. Returns the store path, the home and the label's key.
fn sealed(d: &Path, holds: Holds) -> (PathBuf, KeyHome, Key) {
    let db = d.join("klatch.db");
    let kh = file_home(d);
    let store = open_store_in(&db, &kh).unwrap();
    store.policy_set("sealed:secret", Some("1"), 1).unwrap();
    let right = crate::keys::create(kh.source.as_ref(), &label_name())
        .unwrap()
        .0;
    store.set_label_keys(label_ring_in(&db, &kh, &[LABEL.to_string()]).unwrap());
    store.join("r", "alice", 1).unwrap();
    if holds != Holds::Nothing {
        let msg = NewMessage::new(("r", "alice"), Attribution::Unattributed, LABEL, "words");
        store.post_as(&msg, 10).unwrap();
    }
    if holds == Holds::ArchivedOnly {
        let dir = d.join("archive");
        std::fs::create_dir_all(&dir).unwrap();
        store
            .archive_before("r", 500, &dir.join("r-100.db"), &store_key_of(&kh))
            .unwrap();
    }
    (db, kh, right)
}

fn lose(kh: &KeyHome) {
    kh.source.delete(&label_name()).unwrap();
}

fn other_key() -> Key {
    Key::generate().unwrap()
}

/// The recover is refused, no key of the label is stored, and the message is returned.
fn refused(db: &Path, kh: &KeyHome, code_of: &Key) -> String {
    let err = restore_label_key_in(db, kh, LABEL, code_of)
        .expect_err("the code was accepted")
        .to_string();
    assert!(held(kh).is_none(), "a refused recover stored a key: {err}");
    err
}

#[test]
fn a_code_that_opens_nothing_of_the_label_is_refused_and_the_right_one_is_stored() {
    let d = scratch("wrong");
    let (db, kh, right) = sealed(&d, Holds::Live);
    lose(&kh);
    for wrong in [other_key(), store_key_of(&kh)] {
        let err = refused(&db, &kh, &wrong);
        assert!(
            err.contains("does not open") && err.contains("nothing was changed"),
            "{err}"
        );
    }
    restore_label_key_in(&db, &kh, LABEL, &right).unwrap();
    assert!(held(&kh) == Some(right));
}

#[test]
fn a_label_whose_sealed_texts_are_all_in_an_archive_is_checked_against_the_archive() {
    let d = scratch("archive");
    let (db, kh, right) = sealed(&d, Holds::ArchivedOnly);
    lose(&kh);
    assert!(refused(&db, &kh, &other_key()).contains("does not open"));
    restore_label_key_in(&db, &kh, LABEL, &right).unwrap();
    assert!(held(&kh) == Some(right));
}

#[test]
fn a_sealed_label_with_nothing_sealed_takes_no_code_and_says_how_to_make_a_key() {
    let d = scratch("empty");
    let (db, kh, right) = sealed(&d, Holds::Nothing);
    lose(&kh);
    let err = refused(&db, &kh, &right);
    assert!(
        err.contains("no sealed text") && err.contains("klatch admin seal-label secret"),
        "{err}"
    );
}

#[test]
fn a_label_that_is_not_sealed_takes_no_code() {
    let d = scratch("unsealed");
    let db = d.join("klatch.db");
    let kh = file_home(&d);
    drop(open_store_in(&db, &kh).unwrap());
    let err = refused(&db, &kh, &other_key());
    assert!(err.contains("is not sealed"), "{err}");
}

#[test]
fn an_archive_that_cannot_be_read_is_named_when_nothing_else_can_vouch_for_the_code() {
    let d = scratch("unreadable");
    let (db, kh, right) = sealed(&d, Holds::Nothing);
    lose(&kh);
    std::fs::create_dir_all(d.join("archive")).unwrap();
    std::fs::write(d.join("archive").join("torn.db"), b"not an archive").unwrap();
    let err = refused(&db, &kh, &right);
    assert!(err.contains("torn.db"), "{err}");
}

#[test]
fn an_unreadable_archive_does_not_stop_a_code_the_live_store_vouches_for() {
    let d = scratch("unreadable-live");
    let (db, kh, right) = sealed(&d, Holds::Live);
    lose(&kh);
    std::fs::create_dir_all(d.join("archive")).unwrap();
    std::fs::write(d.join("archive").join("torn.db"), b"not an archive").unwrap();
    restore_label_key_in(&db, &kh, LABEL, &right).unwrap();
    assert!(held(&kh) == Some(right));
}

#[test]
fn the_code_from_before_a_rotation_is_refused() {
    let d = scratch("rotated");
    let (db, kh, old) = sealed(&d, Holds::Live);
    let new = rotate_label_key_in(&db, &kh, LABEL, &|_| Ok(())).unwrap();
    lose(&kh);
    assert!(refused(&db, &kh, &old).contains("does not open"));
    restore_label_key_in(&db, &kh, LABEL, &new).unwrap();
}

#[test]
fn the_old_code_is_taken_when_a_rotation_died_before_the_store_moved() {
    let d = scratch("half");
    let (db, kh, old) = sealed(&d, Holds::Live);
    rotate_label_key_in(&db, &kh, LABEL, &|s| match s {
        Step::NextStored => bail!("stands for a crash"),
        _ => Ok(()),
    })
    .unwrap_err();
    lose(&kh);
    restore_label_key_in(&db, &kh, LABEL, &old).unwrap();
    assert!(held(&kh) == Some(old));
}

#[test]
fn the_key_already_there_stays_and_a_different_one_never_replaces_it() {
    let d = scratch("present");
    let (db, kh, right) = sealed(&d, Holds::Nothing);
    restore_label_key_in(&db, &kh, LABEL, &right).unwrap();
    let err = restore_label_key_in(&db, &kh, LABEL, &other_key())
        .unwrap_err()
        .to_string();
    assert!(err.contains("already has a different key"), "{err}");
    assert!(held(&kh) == Some(right));
}

#[test]
fn with_no_store_no_code_is_taken_and_no_store_is_made() {
    let d = scratch("nostore");
    let db = d.join("klatch.db");
    let kh = file_home(&d);
    let err = refused(&db, &kh, &other_key());
    assert!(err.contains("nothing was changed"), "{err}");
    assert!(!db.exists(), "a store was made");
    assert!(kh.source.get(NAME).unwrap().is_none(), "a key was made");
}

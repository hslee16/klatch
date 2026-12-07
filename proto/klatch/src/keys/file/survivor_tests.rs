//! Tests for the `NotFound` guards of `FileKeys` that a mutation run found unpinned (#723, from #407): a failure that is
//! not "no such file" must surface as an error, never read as a missing key or a finished removal.

use super::*;

fn scratch(tag: &str) -> crate::store::test_dir::TestDir {
    crate::store::test_dir::TestDir::new(&format!("keys-survivor-{tag}"))
}

#[test]
fn a_read_that_fails_for_a_reason_other_than_not_found_is_an_error_not_a_missing_key() {
    let d = scratch("notdir");
    // the key directory is a plain file, so looking inside it fails with "not a directory", not "not found"
    let blocker = d.join("blocker");
    std::fs::write(&blocker, b"x").unwrap();
    assert!(
        FileKeys::new(&blocker).get("store").is_err(),
        "an unreadable key location read as no key"
    );
}

#[test]
fn a_delete_that_fails_for_a_reason_other_than_not_found_is_an_error() {
    let d = scratch("deldir");
    std::fs::create_dir_all(d.join("store.key")).unwrap();
    assert!(
        FileKeys::new(&d).delete("store").is_err(),
        "a failed removal was reported as done"
    );
    assert!(d.join("store.key").is_dir(), "the directory was touched");
}

/// #2322: one byte too many is the same refusal as too few, not a read failure.
#[test]
fn a_key_file_longer_than_a_key_is_refused_as_not_a_key() {
    let d = scratch("long");
    let src = FileKeys::new(&d);
    src.put("store", &Key::from_bytes([7; 32])).unwrap();
    std::fs::write(d.join("store.key"), [7u8; KEY_LEN + 1]).unwrap();
    let err = src.get("store").unwrap_err();
    assert!(
        matches!(&err, Error::Bad(m) if m.ends_with("is not a 32-byte key")),
        "{err}"
    );
}

/// #2322: the system's own text for a refused link also says "symbolic links", so the whole sentence is checked.
#[test]
fn a_linked_key_file_is_a_bad_key_that_must_be_the_file_itself() {
    let d = scratch("linked");
    std::os::unix::fs::symlink(d.join("nowhere"), d.join("store.key")).unwrap();
    let err = FileKeys::new(&d).get("store").unwrap_err();
    assert!(
        matches!(&err, Error::Bad(m) if m.ends_with("a key file must be the file itself")),
        "{err}"
    );
}

#[test]
fn a_failure_to_open_that_is_not_a_link_is_not_reported_as_one() {
    let d = scratch("notlink");
    let blocker = d.join("blocker");
    std::fs::write(&blocker, b"x").unwrap();
    let err = FileKeys::new(&blocker).get("store").unwrap_err();
    assert!(
        matches!(&err, Error::Store(m) if !m.contains("must be the file itself")),
        "{err}"
    );
}

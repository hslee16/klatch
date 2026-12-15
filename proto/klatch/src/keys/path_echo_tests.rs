//! #1809: a key file or a key bundle named by `KLATCH_KEY_DIR` or `KLATCH_IDENTITY_FILE` is named in an error escaped.
//! Every test makes the real call fail on a path holding an escape sequence, a bidi override and a zero width
//! character, and checks the error text.

use super::bundle::{Bundle, Token};
use super::file::FileKeys;
use super::{Key, KeySource};
use crate::domain::path_echo_fixture::{NASTY, Scratch, clean, nasty_gone};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

fn msg(r: Result<impl Sized, super::Error>) -> String {
    match r {
        Ok(_) => panic!("the call was expected to fail"),
        Err(e) => e.to_string(),
    }
}

/// A key directory below a plain file: it cannot be made, and nothing inside it can be looked up.
fn under_a_file(s: &Scratch) -> PathBuf {
    let blocker = s.0.join("blocker");
    std::fs::write(&blocker, b"x").unwrap();
    blocker.join(NASTY)
}

fn key() -> Key {
    Key::from_bytes([7; 32])
}

fn is_root_here(s: &Scratch) -> bool {
    // a file this user made is owned by this user; root reads and writes whatever the mode says
    let probe = s.0.join("probe");
    std::fs::write(&probe, b"x").unwrap();
    std::fs::set_permissions(&probe, std::fs::Permissions::from_mode(0o0)).unwrap();
    std::fs::read(&probe).is_ok()
}

fn put_key(dir: &Path) -> PathBuf {
    FileKeys::new(dir).put("store", &key()).unwrap();
    dir.join("store.key")
}

#[test]
fn the_key_directory_that_cannot_be_made_is_escaped() {
    let s = Scratch::new("kf-mk");
    clean(&msg(FileKeys::new(&under_a_file(&s)).put("store", &key())));
}

#[test]
fn the_key_directory_that_cannot_be_set_private_is_escaped() {
    let s = Scratch::new("kf-chmod");
    let me = std::fs::metadata(&s.0).unwrap().uid();
    // a link to a directory this user does not own: making it succeeds, setting its mode is refused
    if std::fs::metadata("/etc").unwrap().uid() == me {
        return;
    }
    let link = s.0.join(NASTY);
    std::os::unix::fs::symlink("/etc", &link).unwrap();
    clean(&msg(FileKeys::new(&link).put("store", &key())));
}

#[test]
fn a_key_that_cannot_be_looked_up_is_escaped() {
    let s = Scratch::new("kf-meta");
    clean(&msg(FileKeys::new(&under_a_file(&s)).get("store")));
}

#[test]
fn a_key_file_other_users_can_read_is_escaped() {
    let s = Scratch::new("kf-loose");
    let file = put_key(&s.nasty());
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
    clean(&msg(FileKeys::new(file.parent().unwrap()).get("store")));
}

#[test]
fn a_key_file_that_cannot_be_read_is_escaped() {
    let s = Scratch::new("kf-read");
    if is_root_here(&s) {
        return;
    }
    let file = put_key(&s.nasty());
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o0)).unwrap();
    clean(&msg(FileKeys::new(file.parent().unwrap()).get("store")));
}

#[test]
fn a_key_file_that_is_not_a_key_is_escaped() {
    let s = Scratch::new("kf-short");
    let file = put_key(&s.nasty());
    std::fs::write(&file, b"short").unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
    clean(&msg(FileKeys::new(file.parent().unwrap()).get("store")));
}

#[test]
fn a_temporary_key_file_that_cannot_be_written_is_escaped() {
    let s = Scratch::new("kf-tmp");
    let dir = s.nasty();
    // the directory is missing, so the temporary file cannot be created (put itself makes the directory first)
    clean(&msg(super::file::create_temp(
        &dir.join("gone").join("store.key"),
    )));
}

#[test]
fn a_key_file_that_cannot_be_replaced_is_escaped() {
    let s = Scratch::new("kf-rename");
    let dir = s.nasty();
    std::fs::create_dir_all(dir.join("store.key").join("inside")).unwrap();
    clean(&msg(FileKeys::new(&dir).put("store", &key())));
}

#[test]
fn a_key_file_that_cannot_be_removed_is_escaped() {
    let s = Scratch::new("kf-del");
    let dir = s.nasty();
    std::fs::create_dir_all(dir.join("store.key").join("inside")).unwrap();
    clean(&msg(FileKeys::new(&dir).delete("store")));
}

fn bundle() -> Bundle {
    Bundle {
        member: "w-1".into(),
        token: Token::generate().unwrap(),
        store_key: Some(Key::from_bytes([1; 32])),
        label_keys: vec![],
    }
}

#[test]
fn a_bundle_that_cannot_be_written_is_escaped() {
    clean(&msg(bundle().write(&nasty_gone().join("bundle"))));
}

#[test]
fn a_bundle_that_cannot_be_looked_up_is_escaped() {
    clean(&msg(Bundle::read(&nasty_gone())));
}

#[test]
fn a_bundle_other_users_can_read_is_escaped() {
    let s = Scratch::new("kb-loose");
    let file = s.nasty().join("b");
    bundle().write(&file).unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
    clean(&msg(Bundle::read(&file)));
}

#[test]
fn a_bundle_that_cannot_be_read_is_escaped() {
    let s = Scratch::new("kb-read");
    if is_root_here(&s) {
        return;
    }
    let file = s.nasty().join("b");
    bundle().write(&file).unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o0)).unwrap();
    clean(&msg(Bundle::read(&file)));
}

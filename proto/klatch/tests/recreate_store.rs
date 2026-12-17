//! `KLATCH_RECREATE_STORE=1` makes a new store under the old key, and the count of administrative acts kept beside
//! the key belongs to the store it replaces (#2996). Temporary homes only.
mod common;

use common::*;
use std::path::PathBuf;
use std::process::{Command, Output};

fn recreating(h: &Home, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_klatch"))
        .env_remove("KLATCH_IDENTITY_FILE")
        .env("KLATCH_HOME", &h.0)
        .env("KLATCH_KEY_DIR", h.0.join("keys"))
        .env("KLATCH_NAME", "alice")
        .env("KLATCH_RECREATE_STORE", "1")
        .args(args)
        .output()
        .unwrap()
}

/// A home whose store has a key, with `3` administrative acts kept beside it.
fn home_with_kept_number() -> (Home, PathBuf) {
    let h = Home::new().with_store();
    let key = std::fs::read_dir(h.0.join("keys"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().is_some_and(|x| x == "key"))
        .unwrap();
    let kept = key.with_extension("gen");
    std::fs::write(&kept, "3").unwrap();
    (h, kept)
}

fn lose_the_store(h: &Home) {
    for name in ["rooms.db", "rooms.db-wal", "rooms.db-shm"] {
        let _ = std::fs::remove_file(h.0.join(name));
    }
}

fn said(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn a_recreated_store_is_not_refused_as_older_than_the_one_it_replaces() {
    let (h, kept) = home_with_kept_number();
    lose_the_store(&h);
    let o = recreating(&h, &["join", "r"]);
    assert!(o.status.success(), "{}", said(&o));
    let now = std::fs::read_to_string(&kept).unwrap_or_default();
    assert_ne!(now, "3", "the replaced store's number is forgotten");
    h.ok("alice", &["who", "r"]);
}

#[test]
fn a_recreate_that_is_not_asked_for_keeps_the_number() {
    let (h, kept) = home_with_kept_number();
    lose_the_store(&h);
    let o = h.run("alice", &["who", "lobby"]);
    assert!(!o.status.success());
    assert!(said(&o).contains("KLATCH_RECREATE_STORE"), "{}", said(&o));
    assert_eq!(std::fs::read_to_string(&kept).unwrap(), "3");
}

/// The store path is a link into a directory that is not there, so no store can be made and the recreate fails.
#[test]
fn a_recreate_that_fails_keeps_the_number() {
    let (h, kept) = home_with_kept_number();
    lose_the_store(&h);
    std::os::unix::fs::symlink(h.0.join("gone/rooms.db"), h.0.join("rooms.db")).unwrap();
    let o = recreating(&h, &["join", "r"]);
    assert!(!o.status.success());
    assert_eq!(std::fs::read_to_string(&kept).unwrap(), "3");
}

#[test]
fn the_variable_with_a_store_present_does_not_reset_the_older_copy_check() {
    let (h, kept) = home_with_kept_number();
    let o = recreating(&h, &["who", "lobby"]);
    assert!(!o.status.success());
    assert!(said(&o).contains("older copy"), "{}", said(&o));
    assert_eq!(std::fs::read_to_string(&kept).unwrap(), "3");
}

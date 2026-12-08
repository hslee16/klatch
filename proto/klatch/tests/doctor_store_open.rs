//! `klatch doctor` does not call a store ok that the commands refuse (#2386): one written by a newer klatch, or one
//! whose files or directory cannot be written. It reads only, so the store it inspects is left as it was found.
#![cfg(unix)]
mod common;

use common::*;
use klatch::keys::{FileKeys, KeySource};
use klatch::store::SCHEMA_VERSION;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn doctor(h: &Home) -> Output {
    doctor_at(h, &h.0)
}

fn doctor_at(h: &Home, store_home: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_klatch"))
        .env_remove("KLATCH_IDENTITY_FILE")
        .current_dir(&h.0)
        .env_clear()
        .env("HOME", &h.0)
        .env("KLATCH_HOME", store_home)
        .env("KLATCH_KEY_DIR", h.0.join("keys"))
        .arg("doctor")
        .output()
        .unwrap()
}

fn store_line(o: &Output) -> String {
    let t = out(o);
    t.lines()
        .find(|l| l.contains("store: "))
        .unwrap_or_else(|| panic!("no store line in:\n{t}"))
        .to_string()
}

fn db(h: &Home) -> PathBuf {
    h.0.join("rooms.db")
}

fn sidecar(h: &Home, suffix: &str) -> PathBuf {
    h.0.join(format!("rooms.db{suffix}"))
}

/// A store of its own with one member, and no sidecar files left beside it.
fn a_store() -> Home {
    let h = Home::new();
    h.ok("alice", &["join", "lobby"]);
    assert!(!sidecar(&h, "-wal").exists(), "the test expects no -wal");
    h
}

/// A connection to the test's own store, unlocked with the key in its own key directory.
fn raw(h: &Home) -> rusqlite::Connection {
    let source = FileKeys::new(&h.0.join("keys"));
    let found = std::fs::read_dir(h.0.join("keys"))
        .unwrap()
        .filter_map(|e| {
            let name = e.unwrap().file_name().into_string().unwrap();
            name.strip_suffix(".key").map(String::from)
        })
        .find(|n| n.starts_with("store"))
        .expect("a store key file");
    let conn = rusqlite::Connection::open(db(h)).unwrap();
    conn.pragma_update(
        None,
        "key",
        source
            .get(&found)
            .unwrap()
            .unwrap()
            .sqlcipher_pragma()
            .as_str(),
    )
    .unwrap();
    conn
}

fn set_schema(h: &Home, version: i64) {
    raw(h).pragma_update(None, "user_version", version).unwrap();
}

fn schema(h: &Home) -> i64 {
    raw(h)
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap()
}

fn chmod(p: &Path, mode: u32) {
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode)).unwrap();
}

fn mode(p: &Path) -> u32 {
    std::fs::metadata(p).unwrap().permissions().mode() & 0o777
}

/// Root writes whatever the modes say, so these cases cannot be made for it.
fn root() -> bool {
    klatch::harness::this_uid() == 0
}

#[test]
fn a_healthy_store_is_ok() {
    let h = a_store();
    let o = doctor(&h);
    let l = store_line(&o);
    assert!(o.status.success(), "{}", out(&o));
    assert!(l.starts_with("ok") && l.contains("encrypted"), "{l}");
    assert!(!l.contains("migrat"), "{l}");
}

#[test]
fn a_store_from_a_newer_klatch_is_a_failure_and_is_left_alone() {
    let h = a_store();
    set_schema(&h, SCHEMA_VERSION + 1);
    let before = std::fs::read(db(&h)).unwrap();
    let o = doctor(&h);
    let l = store_line(&o);
    assert_eq!(o.status.code(), Some(1), "{}", out(&o));
    assert!(l.starts_with("FAIL"), "{l}");
    assert_has(
        &l,
        &[
            "newer klatch",
            &format!("schema {}", SCHEMA_VERSION + 1),
            &format!("knows {SCHEMA_VERSION}"),
        ],
    );
    assert!(out(&o).contains("upgrade"), "no fix named: {}", out(&o));
    assert_eq!(std::fs::read(db(&h)).unwrap(), before);
}

#[test]
fn a_pending_migration_is_noted_and_not_run() {
    let h = a_store();
    set_schema(&h, SCHEMA_VERSION - 1);
    let o = doctor(&h);
    let l = store_line(&o);
    assert!(o.status.success(), "{}", out(&o));
    assert!(l.starts_with("ok"), "{l}");
    assert_has(
        &l,
        &[
            &format!("schema {}", SCHEMA_VERSION - 1),
            "migrates",
            "older klatch",
        ],
    );
    assert_eq!(schema(&h), SCHEMA_VERSION - 1, "doctor migrated the store");
}

#[test]
fn a_read_only_database_file_is_a_failure_and_doctor_makes_no_file_beside_it() {
    if root() {
        return;
    }
    let h = a_store();
    chmod(&db(&h), 0o400);
    let before = std::fs::read(db(&h)).unwrap();
    let o = doctor(&h);
    let l = store_line(&o);
    assert_eq!(o.status.code(), Some(1), "{}", out(&o));
    assert!(l.starts_with("FAIL"), "{l}");
    assert_has(&l, &["cannot be written", "rooms.db"]);
    assert!(out(&o).contains("chmod u+w"), "{}", out(&o));
    assert_eq!(std::fs::read(db(&h)).unwrap(), before);
    assert_eq!(mode(&db(&h)), 0o400);
    for suffix in ["-wal", "-shm", "-journal"] {
        assert!(!sidecar(&h, suffix).exists(), "doctor made {suffix}");
    }
    // the fix doctor names is then enough
    chmod(&db(&h), 0o600);
    h.ok("alice", &["post", "lobby", "writable again"]);
}

#[test]
fn a_read_only_database_still_has_its_schema_checked() {
    if root() {
        return;
    }
    let h = a_store();
    set_schema(&h, SCHEMA_VERSION + 1);
    chmod(&db(&h), 0o400);
    let l = store_line(&doctor(&h));
    assert!(l.starts_with("FAIL") && l.contains("newer klatch"), "{l}");
    assert!(!sidecar(&h, "-shm").exists(), "doctor made -shm");
}

#[test]
fn a_read_only_sidecar_file_is_a_failure_that_names_it() {
    if root() {
        return;
    }
    let h = a_store();
    std::fs::write(sidecar(&h, "-wal"), b"").unwrap();
    chmod(&sidecar(&h, "-wal"), 0o400);
    let o = doctor(&h);
    let l = store_line(&o);
    assert_eq!(o.status.code(), Some(1), "{}", out(&o));
    assert!(l.starts_with("FAIL"), "{l}");
    assert_has(&l, &["cannot be written", "rooms.db-wal"]);
}

#[test]
fn a_read_only_store_directory_is_a_failure_that_names_it() {
    if root() {
        return;
    }
    let h = a_store();
    // the store keeps its place (the key is named after it), so the directory of the whole home is shut
    chmod(&h.0, 0o500);
    let o = doctor(&h);
    chmod(&h.0, 0o700);
    let l = store_line(&o);
    assert_eq!(o.status.code(), Some(1), "{}", out(&o));
    assert!(l.starts_with("FAIL"), "{l}");
    assert_has(&l, &["cannot be written", "(the directory)"]);
}

#[test]
fn a_store_that_cannot_be_created_is_a_failure() {
    if root() {
        return;
    }
    let h = Home::new();
    let shut = h.0.join("shut");
    std::fs::create_dir(&shut).unwrap();
    chmod(&shut, 0o500);
    let o = doctor_at(&h, &shut.join("deeper"));
    chmod(&shut, 0o700);
    let l = store_line(&o);
    assert_eq!(o.status.code(), Some(1), "{}", out(&o));
    assert!(l.starts_with("FAIL"), "{l}");
    assert_has(&l, &["cannot be created", "shut"]);
    assert!(!shut.join("deeper").exists(), "doctor made the directory");
}

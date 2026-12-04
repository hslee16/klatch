//! Who can read the store's files (#2148). The store is encrypted, but the key file beside it is 0600 in a 0700
//! directory, so the store follows: a directory klatch makes is 0700 and the database, its `-wal`, `-shm` and
//! `-journal` files and the wake lock files are 0600, whatever the umask (these tests run klatch under umask 022, the
//! usual one). Files klatch owns are tightened when it opens an old store; a directory the operator chose with
//! `KLATCH_HOME` is left alone, and `klatch doctor` warns about it with the fix.
#![cfg(unix)]
mod common;

use common::*;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn mode(p: &Path) -> u32 {
    std::fs::metadata(p).unwrap().permissions().mode() & 0o777
}

fn chmod(p: &Path, m: u32) {
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(m)).unwrap();
}

/// klatch with an empty environment but for the throwaway HOME and key directory, under umask 022.
fn klatch(home: &Path, klatch_home: Option<&Path>, who: &str, args: &[&str]) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_klatch"));
    c.env_remove("KLATCH_IDENTITY_FILE")
        .env_clear()
        .env("HOME", home)
        .env("KLATCH_KEY_DIR", home.join("keys"))
        .env("KLATCH_NAME", who)
        .current_dir(home)
        .args(args);
    if let Some(k) = klatch_home {
        c.env("KLATCH_HOME", k);
    }
    // SAFETY: umask is async-signal-safe and touches nothing of the parent.
    unsafe {
        c.pre_exec(|| {
            libc::umask(0o022);
            Ok(())
        });
    }
    c.output().unwrap()
}

fn ok(o: &Output) {
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
}

/// The database and the sidecar files that exist beside it.
fn store_files(dir: &Path) -> Vec<PathBuf> {
    [
        "rooms.db",
        "rooms.db-wal",
        "rooms.db-shm",
        "rooms.db-journal",
    ]
    .iter()
    .map(|n| dir.join(n))
    .filter(|p| p.exists())
    .collect()
}

fn assert_private(dir: &Path) {
    let files = store_files(dir);
    assert!(
        files.iter().any(|f| f.ends_with("rooms.db")),
        "no store in {dir:?}"
    );
    for f in files {
        assert_eq!(mode(&f), 0o600, "{f:?} is not 0600");
    }
}

#[test]
fn a_directory_klatch_makes_is_0700_and_the_store_files_are_0600() {
    let root = Home::new();
    let fresh = root.0.join("fresh");
    ok(&klatch(&root.0, Some(&fresh), "a", &["join", "lobby"]));
    assert_eq!(mode(&fresh), 0o700);
    assert_private(&fresh);
}

#[test]
fn the_modes_hold_after_the_store_is_opened_again() {
    let root = Home::new();
    let fresh = root.0.join("fresh");
    ok(&klatch(&root.0, Some(&fresh), "a", &["join", "lobby"]));
    ok(&klatch(
        &root.0,
        Some(&fresh),
        "a",
        &["post", "lobby", "hello"],
    ));
    ok(&klatch(&root.0, Some(&fresh), "b", &["join", "lobby"]));
    assert_eq!(mode(&fresh), 0o700);
    assert_private(&fresh);
}

#[test]
fn an_existing_world_readable_store_is_tightened_when_opened_and_its_directory_is_left_alone() {
    let root = Home::new();
    let place = root.0.join("shared");
    std::fs::create_dir(&place).unwrap();
    chmod(&place, 0o755);
    ok(&klatch(&root.0, Some(&place), "a", &["join", "lobby"]));
    for f in store_files(&place) {
        chmod(&f, 0o644);
    }
    ok(&klatch(&root.0, Some(&place), "a", &["read", "lobby"]));
    assert_private(&place);
    assert_eq!(
        mode(&place),
        0o755,
        "a directory the operator chose was changed"
    );
}

#[test]
fn the_default_klatch_directory_is_tightened_too() {
    let root = Home::new();
    let home = root.0.join("home");
    std::fs::create_dir_all(home.join(".klatch")).unwrap();
    chmod(&home.join(".klatch"), 0o755);
    ok(&klatch(&home, None, "a", &["join", "lobby"]));
    assert_eq!(mode(&home.join(".klatch")), 0o700);
    assert_private(&home.join(".klatch"));
}

#[test]
fn a_wake_lock_file_is_0600() {
    let root = Home::new();
    let fresh = root.0.join("fresh");
    ok(&klatch(&root.0, Some(&fresh), "a", &["join", "lobby"]));
    ok(&klatch(
        &root.0,
        Some(&fresh),
        "a",
        &["wake", "--timeout", "1"],
    ));
    let lock = fresh.join("wake-a.lock");
    assert!(lock.exists());
    assert_eq!(mode(&lock), 0o600);
}

fn doctor_line(home: &Path, klatch_home: &Path) -> String {
    let o = klatch(home, Some(klatch_home), "a", &["doctor"]);
    let text = String::from_utf8_lossy(&o.stdout).into_owned();
    let lines: Vec<&str> = text.lines().collect();
    let at = lines
        .iter()
        .position(|l| l.contains("store permissions:"))
        .unwrap_or_else(|| panic!("no store permissions line in:\n{text}"));
    // the line and its fix line
    lines[at..lines.len().min(at + 2)].join("\n")
}

#[test]
fn doctor_warns_about_a_store_others_can_read_and_says_the_fix() {
    let root = Home::new();
    let place = root.0.join("shared");
    ok(&klatch(&root.0, Some(&place), "a", &["join", "lobby"]));
    chmod(&place, 0o755);
    chmod(&place.join("rooms.db"), 0o644);
    let line = doctor_line(&root.0, &place);
    assert!(line.starts_with("warn"), "{line}");
    assert!(
        line.contains("chmod 700") && line.contains("chmod 600"),
        "{line}"
    );
    // doctor only reports: it changed nothing
    assert_eq!(mode(&place), 0o755);
    assert_eq!(mode(&place.join("rooms.db")), 0o644);
}

#[test]
fn doctor_is_content_with_a_private_store() {
    let root = Home::new();
    let fresh = root.0.join("fresh");
    ok(&klatch(&root.0, Some(&fresh), "a", &["join", "lobby"]));
    let line = doctor_line(&root.0, &fresh);
    assert!(line.starts_with("ok"), "{line}");
}

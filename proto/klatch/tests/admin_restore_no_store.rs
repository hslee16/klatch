//! A backup and the recovery code where there is no store (#2367): a new or wiped machine. A recovery code cannot be
//! checked there, so `recover` must not call it wrong or count it, and both `recover` and `restore` must say a way
//! out that works: put the backup at the store path, then `recover`. What proves either act is unchanged.
mod common;

use common::admin::*;
use common::pty::*;
use common::*;
use std::path::PathBuf;

const SAID: &str = "kept across the machines";

/// An old machine with one message, its backup file and its recovery code. The home is returned to keep the files.
fn old_machine() -> (Home, PathBuf, String) {
    let h = Home::new();
    h.ok("alice", &["join", "lobby"]);
    h.ok("alice", &["post", "lobby", SAID]);
    let code = recovery_code_of(&h);
    let file = h.0.join("backup.db");
    let made = h.admin(&["backup", file.to_str().unwrap()], &[]);
    assert!(made.ok(), "{}", made.text);
    (h, file, code)
}

fn nothing_was_made(h: &Home) {
    assert!(
        !h.0.join("rooms.db.recovery-fails").exists(),
        "an attempt was charged although nothing could be checked"
    );
    assert!(
        !h.0.join("keys").exists() || files_under(&h.0.join("keys")).is_empty(),
        "a key was installed"
    );
}

fn recover_with(h: &Home, code: &str) -> PtyRun {
    run_on_pty_piped(admin_cmd(h, &["recover"]), &["recover"], code)
}

#[test]
fn recover_with_no_store_does_not_call_the_code_wrong_or_count_it() {
    let (_old, _file, code) = old_machine();
    let new = Home::new();
    // more than the three free attempts: a charged one would be locked out by now
    for _ in 0..5 {
        let r = recover_with(&new, &code);
        assert!(!r.ok(), "{}", r.text);
        assert_has(
            &r.text,
            &[
                "there is no store file",
                "nothing was counted or changed",
                "klatch admin restore",
                "rooms.db",
            ],
        );
        assert_lacks(&r.text, &["wrong", "on record", "wait"]);
        assert_lacks(&r.text, &[&code]);
        nothing_was_made(&new);
        assert!(!new.0.join("rooms.db").exists(), "a store was made");
    }
}

#[test]
fn recover_with_an_empty_or_plaintext_file_at_the_store_path_is_not_counted_either() {
    let (_old, _file, code) = old_machine();
    for (content, said) in [
        (&b""[..], "the file there is empty"),
        (
            &b"SQLite format 3\0 and then some text"[..],
            "the file there is a plaintext database",
        ),
    ] {
        let new = Home::new();
        std::fs::write(new.0.join("rooms.db"), content).unwrap();
        let r = recover_with(&new, &code);
        assert!(!r.ok(), "{}", r.text);
        assert_has(&r.text, &[said, "nothing was counted or changed"]);
        assert_lacks(&r.text, &["wrong", "on record"]);
        nothing_was_made(&new);
        assert_eq!(std::fs::read(new.0.join("rooms.db")).unwrap(), content);
    }
}

fn restore_with(h: &Home, file: &std::path::Path, typed: &[&str]) -> PtyRun {
    run_on_pty(admin_cmd(h, &["restore", file.to_str().unwrap()]), typed)
}

fn nothing_installed(h: &Home) {
    assert!(!h.0.join("rooms.db").exists(), "a store was made");
    assert!(
        !h.0.join("keys").exists() || files_under(&h.0.join("keys")).is_empty(),
        "a key was installed"
    );
    assert!(!h.0.join("rooms.db.restoring").exists());
    assert!(!h.0.join("rooms.db.proving").exists());
}

#[test]
fn restore_on_an_empty_machine_installs_the_store_and_the_key_together() {
    let (old, file, code) = old_machine();
    let new = Home::new();
    let r = restore_with(&new, &file, &[&code, "restore"]);
    assert!(r.ok(), "{}", r.text);
    assert_has(&r.text, &["restored", "no store and no key"]);
    assert_lacks(&r.text, &[&code, "wrong"]);
    // the store and the key are both there, and the ordinary commands use them without making another key
    assert!(new.0.join("rooms.db").exists());
    assert_eq!(key_count(&new.0.join("keys")), 1);
    let read = new.ok("bob", &["history", "lobby"]);
    assert_has(&read, &[SAID]);
    assert_eq!(key_count(&new.0.join("keys")), 1);
    // the installed key is the key of the old machine, which the recovery code stands for
    let (old_keys, new_keys) = (
        key_paths(&old.0.join("keys")),
        key_paths(&new.0.join("keys")),
    );
    assert_eq!(
        std::fs::read(&old_keys[0]).unwrap(),
        std::fs::read(&new_keys[0]).unwrap()
    );
    // nothing is left on record, and nothing is left half done
    assert!(!new.0.join("rooms.db.recovery-fails").exists());
    assert!(!new.0.join("rooms.db.restoring").exists());
}

#[test]
fn restore_on_an_empty_machine_makes_the_store_directory_when_there_is_none() {
    let (_old, file, code) = old_machine();
    let new = Home::new();
    std::fs::remove_dir_all(&new.0).unwrap();
    let r = restore_with(&new, &file, &[&code, "restore"]);
    assert!(r.ok(), "{}", r.text);
    assert!(new.0.join("rooms.db").exists());
}

#[test]
fn a_wrong_code_on_an_empty_machine_is_counted_and_installs_nothing() {
    let (_old, file, _code) = old_machine();
    let other = Home::new();
    let other_code = recovery_code_of(&other);
    let new = Home::new();
    for typed in [&other_code[..], "KLATCH-AAAA-AAAA", "not a code"] {
        let r = restore_with(&new, &file, &[typed, "restore"]);
        assert!(!r.ok(), "{}", r.text);
        assert_has(&r.text, &["wrong", "on record"]);
        nothing_installed(&new);
    }
    let attempts = std::fs::read_to_string(new.0.join("rooms.db.recovery-fails")).unwrap();
    assert_eq!(attempts.lines().count(), 3);
}

#[test]
fn the_failure_limit_holds_on_an_empty_machine_even_for_the_right_code() {
    let (_old, file, code) = old_machine();
    let new = Home::new();
    for _ in 0..3 {
        let r = restore_with(&new, &file, &["KLATCH-AAAA-AAAA", "restore"]);
        assert!(!r.ok(), "{}", r.text);
    }
    let r = restore_with(&new, &file, &[&code, "restore"]);
    assert!(!r.ok(), "{}", r.text);
    assert_has(&r.text, &["try again in"]);
    nothing_installed(&new);
}

#[test]
fn a_backup_with_damaged_pages_is_refused_even_with_the_right_code() {
    let (_old, file, code) = old_machine();
    let mut bytes = std::fs::read(&file).unwrap();
    let at = bytes.len() / 2;
    for b in &mut bytes[at..at + 64] {
        *b ^= 0xFF;
    }
    let damaged = file.with_file_name("damaged.db");
    std::fs::write(&damaged, bytes).unwrap();
    let new = Home::new();
    let r = restore_with(&new, &damaged, &[&code, "restore"]);
    assert!(!r.ok(), "{}", r.text);
    assert_lacks(&r.text, &[&code]);
    nothing_installed(&new);
}

#[test]
fn a_file_that_cannot_be_a_backup_is_refused_before_a_code_is_asked_for() {
    let (_old, _file, code) = old_machine();
    let new = Home::new();
    for (name, content) in [
        ("empty.db", &b""[..]),
        ("plain.db", &b"SQLite format 3\0 and then some text"[..]),
    ] {
        let path = new.0.join(name);
        std::fs::write(&path, content).unwrap();
        let r = restore_with(&new, &path, &[&code, "restore"]);
        assert!(!r.ok(), "{}", r.text);
        assert_has(&r.text, &["cannot be restored", "nothing was counted"]);
        assert!(!new.0.join("rooms.db.recovery-fails").exists());
    }
    let r = restore_with(&new, &new.0.join("missing.db"), &[&code, "restore"]);
    assert!(!r.ok(), "{}", r.text);
    assert!(!new.0.join("rooms.db.recovery-fails").exists());
    nothing_installed(&new);
}

#[test]
fn a_typed_confirmation_that_does_not_match_installs_nothing() {
    let (_old, file, code) = old_machine();
    let new = Home::new();
    let r = restore_with(&new, &file, &[&code, "nope"]);
    assert!(!r.ok(), "{}", r.text);
    assert_has(&r.text, &["not confirmed"]);
    nothing_installed(&new);
}

#[test]
fn restore_never_replaces_a_store_or_a_key_that_is_there() {
    let (_old, file, code) = old_machine();
    // a store that is there, with no key: the recovery route, not a restore
    let with_store = Home::new();
    std::fs::copy(&file, with_store.0.join("rooms.db")).unwrap();
    let before = std::fs::read(with_store.0.join("rooms.db")).unwrap();
    let r = restore_with(&with_store, &file, &[&code, "restore"]);
    assert!(!r.ok(), "{}", r.text);
    assert_has(&r.text, &["klatch admin recover"]);
    assert_eq!(
        std::fs::read(with_store.0.join("rooms.db")).unwrap(),
        before
    );
    assert!(
        !with_store.0.join("keys").exists() || files_under(&with_store.0.join("keys")).is_empty()
    );
    // a key that is there, with no store: the key is not replaced
    let with_key = Home::new();
    with_key.ok("carol", &["join", "lobby"]);
    // only the keys: the kept store generation is beside them (#2977)
    let mut keys = files_under(&with_key.0.join("keys"));
    keys.retain(|f| f.extension().is_some_and(|e| e == "key"));
    assert_eq!(keys.len(), 1);
    let key_before = std::fs::read(&keys[0]).unwrap();
    for f in std::fs::read_dir(&with_key.0).unwrap().flatten() {
        if f.file_name().to_string_lossy().starts_with("rooms.db") {
            std::fs::remove_file(f.path()).unwrap();
        }
    }
    let r = restore_with(&with_key, &file, &[&code, "restore"]);
    assert!(!r.ok(), "{}", r.text);
    assert_eq!(std::fs::read(&keys[0]).unwrap(), key_before);
    assert!(!with_key.0.join("rooms.db").exists(), "a store was made");
}

#[test]
fn recover_after_a_restore_onto_nothing_has_nothing_to_do() {
    let (_old, file, code) = old_machine();
    let new = Home::new();
    let r = restore_with(&new, &file, &[&code, "restore"]);
    assert!(r.ok(), "{}", r.text);
    let again = restore_with(&new, &file, &[&code, "restore"]);
    // a store and a key are there now: the ordinary restore applies (it asks for the passphrase or the code, as before)
    assert_lacks(&again.text, &["no store and no key"]);
}

#[test]
fn the_way_the_messages_say_brings_the_backup_back() {
    let (_old, file, code) = old_machine();
    let new = Home::new();
    let first = recover_with(&new, &code);
    assert!(!first.ok(), "{}", first.text);
    std::fs::copy(&file, new.0.join("rooms.db")).unwrap();
    let r = recover_with(&new, &code);
    assert!(r.ok(), "{}", r.text);
    assert_has(&r.text, &["the key is back"]);
    let read = new.ok("bob", &["history", "lobby"]);
    assert_has(&read, &[SAID]);
}

#[test]
fn a_wrong_code_against_a_store_is_still_counted_and_called_wrong() {
    let (_old, file, _code) = old_machine();
    let other = Home::new();
    let other_code = recovery_code_of(&other);
    let new = Home::new();
    std::fs::copy(&file, new.0.join("rooms.db")).unwrap();
    let r = recover_with(&new, &other_code);
    assert!(!r.ok(), "{}", r.text);
    assert_has(&r.text, &["wrong", "1 recovery attempt is on record"]);
    assert!(new.0.join("rooms.db.recovery-fails").exists());
}

/// How many key files the directory holds (the `.gen` counter beside them is not a key, #2868).
fn key_count(dir: &std::path::Path) -> usize {
    key_paths(dir).len()
}

fn key_paths(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    files_under(dir)
        .into_iter()
        .filter(|p| p.extension().is_some_and(|x| x == "key"))
        .collect()
}

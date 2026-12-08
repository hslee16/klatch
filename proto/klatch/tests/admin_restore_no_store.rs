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
                "copy the backup file to",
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

#[test]
fn restore_with_no_store_and_no_key_says_the_way_that_works() {
    let (_old, file, _code) = old_machine();
    let new = Home::new();
    let r = run_on_pty(
        admin_cmd(&new, &["restore", file.to_str().unwrap()]),
        &["restore"],
    );
    assert!(!r.ok(), "{}", r.text);
    assert_has(
        &r.text,
        &[
            "there is no store file",
            "copy the backup file to",
            "klatch admin recover",
        ],
    );
    assert_lacks(&r.text, &["restore the key first"]);
    nothing_was_made(&new);
    assert!(!new.0.join("rooms.db").exists(), "a store was made");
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

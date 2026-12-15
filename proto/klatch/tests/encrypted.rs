//! The binary keeps its store encrypted (epic #152): a key is made on first use and kept apart from the data, a
//! plaintext database from an earlier release is converted, and a store whose key is gone is refused loudly.
mod common;

use common::*;
use std::os::unix::fs::MetadataExt;

const FIXTURE_V2: &[u8] = include_bytes!("fixture-v2.db");

fn bytes_of_everything(dir: &std::path::Path) -> Vec<u8> {
    let mut all = Vec::new();
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_file() {
            all.extend(std::fs::read(p).unwrap());
        }
    }
    all
}

fn has(bytes: &[u8], needle: &str) -> bool {
    bytes.windows(needle.len()).any(|w| w == needle.as_bytes())
}

fn key_files(h: &Home) -> Vec<std::path::PathBuf> {
    std::fs::read_dir(h.0.join("keys"))
        .map(|d| {
            d.map(|e| e.unwrap().path())
                .filter(|p| p.extension().is_some_and(|x| x == "key"))
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn a_fresh_store_is_encrypted_with_a_key_made_on_first_use_and_kept_in_its_own_directory() {
    let h = Home::new();
    h.ok("alice", &["join", "vault-room-xyz"]);
    h.ok(
        "alice",
        &["post", "vault-room-xyz", "the-code-is-hunter2-plain"],
    );
    let data = bytes_of_everything(&h.0);
    for secret in ["the-code-is-hunter2-plain", "vault-room-xyz", "alice"] {
        assert!(
            !has(&data, secret),
            "{secret} is readable in the store directory"
        );
    }
    assert!(!data.starts_with(b"SQLite format 3"));
    let keys = key_files(&h);
    assert_eq!(keys.len(), 1, "one key per store: {keys:?}");
    assert_eq!(std::fs::metadata(&keys[0]).unwrap().mode() & 0o777, 0o600);
    assert_eq!(std::fs::metadata(&keys[0]).unwrap().len(), 32);
}

#[test]
fn the_key_never_appears_in_any_output() {
    let h = Home::new();
    let mut seen = String::new();
    for args in [
        vec!["join", "r"],
        vec!["post", "r", "hi"],
        vec!["read", "r"],
        vec!["hook"],
        vec!["who", "r"],
    ] {
        let o = h.run("alice", &args);
        seen.push_str(&String::from_utf8_lossy(&o.stdout));
        seen.push_str(&String::from_utf8_lossy(&o.stderr));
    }
    let key = std::fs::read(&key_files(&h)[0]).unwrap();
    let hex: String = key.iter().map(|b| format!("{b:02x}")).collect();
    assert!(!seen.contains(&hex) && !seen.to_uppercase().contains(&hex.to_uppercase()));
    assert!(
        !seen.contains("KLATCH-"),
        "a recovery code reached ordinary output"
    );
}

fn run_migrating(h: &Home, who: &str, args: &[&str]) -> std::process::Output {
    let mut c = std::process::Command::new(env!("CARGO_BIN_EXE_klatch"));
    c.env_remove("KLATCH_IDENTITY_FILE")
        .env("KLATCH_HOME", &h.0)
        .env("KLATCH_KEY_DIR", h.0.join("keys"))
        .env("KLATCH_NAME", who)
        .env("KLATCH_MIGRATE_PLAINTEXT", "1")
        .args(args);
    c.output().unwrap()
}

#[test]
fn a_plaintext_database_with_no_consent_is_refused_untouched_and_no_key_is_made() {
    // the #2245 attack: a plaintext file put where the store belongs was adopted silently under the real key
    let h = Home::new();
    std::fs::write(h.0.join("rooms.db"), FIXTURE_V2).unwrap();
    let err = h.fail("carol", &["read", "core", "--peek"]);
    assert!(
        err.contains("KLATCH_MIGRATE_PLAINTEXT"),
        "the refusal does not say how to migrate on purpose: {err}"
    );
    assert_eq!(
        std::fs::read(h.0.join("rooms.db")).unwrap(),
        FIXTURE_V2,
        "the planted file was changed"
    );
    assert!(
        key_files(&h).is_empty(),
        "a key was made for a planted file"
    );
    assert_eq!(bytes_of_everything(&h.0), FIXTURE_V2, "something was added");
}

#[test]
fn a_planted_plaintext_file_over_an_existing_key_is_refused_as_a_replaced_store() {
    let h = Home::new();
    h.ok("alice", &["post", "r", "kept"]);
    std::fs::write(h.0.join("rooms.db"), FIXTURE_V2).unwrap();
    let err = h.fail("alice", &["read", "r"]);
    assert!(err.contains("KLATCH_MIGRATE_PLAINTEXT"), "{err}");
    assert!(err.contains("replaced"), "{err}");
    assert_eq!(std::fs::read(h.0.join("rooms.db")).unwrap(), FIXTURE_V2);
}

#[test]
fn a_plaintext_database_from_an_earlier_release_is_converted_with_consent_after_a_backup() {
    let h = Home::new();
    std::fs::write(h.0.join("rooms.db"), FIXTURE_V2).unwrap();
    let o = run_migrating(&h, "carol", &["read", "core", "--peek"]);
    let (out, err) = (
        String::from_utf8_lossy(&o.stdout).into_owned(),
        String::from_utf8_lossy(&o.stderr).into_owned(),
    );
    assert!(o.status.success(), "{err}");
    assert!(out.contains("hello from v2"), "{out}");
    // a visible notice, even with no terminal
    assert!(err.contains("converting"), "no notice: {err}");
    let backups: Vec<_> = std::fs::read_dir(&h.0)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.to_string_lossy().contains("plaintext-backup"))
        .collect();
    assert_eq!(backups.len(), 1, "{backups:?}");
    assert_eq!(std::fs::read(&backups[0]).unwrap(), FIXTURE_V2);
    assert_eq!(
        std::fs::metadata(&backups[0]).unwrap().mode() & 0o777,
        0o600
    );
    assert!(err.contains(&*backups[0].file_name().unwrap().to_string_lossy()));
    assert!(
        !std::fs::read(h.0.join("rooms.db"))
            .unwrap()
            .starts_with(b"SQLite format 3"),
        "the store is still plaintext"
    );
    // the next command needs no consent
    let again = h.ok("carol", &["read", "core", "--peek"]);
    assert!(again.contains("hello from v2"), "{again}");
    let names: Vec<String> = std::fs::read_dir(&h.0)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        names
            .iter()
            .all(|n| !n.ends_with(".old") && !n.ends_with(".encrypting")),
        "{names:?}"
    );
}

fn names(h: &Home) -> Vec<String> {
    std::fs::read_dir(&h.0)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect()
}

#[test]
fn a_conversion_that_died_in_the_swap_does_not_block_the_next_command() {
    let h = Home::new();
    let db = h.0.join("rooms.db");
    std::fs::write(&db, FIXTURE_V2).unwrap();
    std::fs::hard_link(&db, h.0.join("rooms.db.old")).unwrap();
    std::fs::write(h.0.join("rooms.db.encrypting"), b"never put in place").unwrap();
    let o = run_migrating(&h, "carol", &["read", "core", "--peek"]);
    let err = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(o.status.success(), "{err}");
    assert!(String::from_utf8_lossy(&o.stdout).contains("hello from v2"));
    let names = names(&h);
    assert!(
        names
            .iter()
            .all(|n| !n.ends_with(".old") && !n.ends_with(".encrypting")),
        "{names:?}"
    );
}

#[test]
fn another_file_of_the_old_name_stops_the_conversion_before_a_backup_is_written() {
    let h = Home::new();
    std::fs::write(h.0.join("rooms.db"), FIXTURE_V2).unwrap();
    std::fs::write(h.0.join("rooms.db.old"), b"someone's own file").unwrap();
    let o = run_migrating(&h, "carol", &["read", "core", "--peek"]);
    let err = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(!o.status.success());
    assert!(
        err.contains("rooms.db.old") || err.contains("`.old`"),
        "{err}"
    );
    assert!(err.contains("move it"), "{err}");
    assert_eq!(
        std::fs::read(h.0.join("rooms.db.old")).unwrap(),
        b"someone's own file"
    );
    assert_eq!(std::fs::read(h.0.join("rooms.db")).unwrap(), FIXTURE_V2);
    let names = names(&h);
    assert!(
        names.iter().all(|n| !n.contains("plaintext-backup")),
        "{names:?}"
    );
}

#[test]
fn a_backup_a_person_made_under_the_old_name_survives_the_next_command() {
    let h = Home::new();
    h.ok("alice", &["post", "r", "kept"]);
    let (db, old) = (h.0.join("rooms.db"), h.0.join("rooms.db.old"));
    std::fs::copy(&db, &old).unwrap();
    let before = std::fs::read(&old).unwrap();
    let o = h.run("alice", &["read", "r", "--peek"]);
    assert!(o.status.success());
    assert_eq!(std::fs::read(&old).ok(), Some(before));
}

#[test]
fn a_plaintext_leftover_is_removed_and_the_command_says_so_with_no_terminal() {
    let h = Home::new();
    h.ok("alice", &["post", "r", "kept"]);
    let old = h.0.join("rooms.db.old");
    std::fs::write(&old, FIXTURE_V2).unwrap();
    // the record a conversion writes before its swap
    let m = std::fs::metadata(&old).unwrap();
    std::fs::write(
        h.0.join("rooms.db.converting"),
        format!(
            "klatch conversion record 1\n{} {} {}\n",
            m.dev(),
            m.ino(),
            m.len()
        ),
    )
    .unwrap();
    let o = h.run("alice", &["read", "r", "--peek"]);
    let err = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(o.status.success(), "{err}");
    assert!(!old.exists());
    assert!(!h.0.join("rooms.db.converting").exists());
    assert!(
        err.contains("rooms.db.old") && err.contains("removed"),
        "no notice: {err}"
    );
}

#[test]
fn a_plaintext_database_a_person_put_under_the_old_name_survives_the_next_command() {
    let h = Home::new();
    h.ok("alice", &["post", "r", "kept"]);
    let old = h.0.join("rooms.db.old");
    std::fs::write(&old, FIXTURE_V2).unwrap();
    let o = h.run("alice", &["read", "r", "--peek"]);
    assert!(o.status.success());
    assert_eq!(std::fs::read(&old).unwrap(), FIXTURE_V2);
}

#[test]
fn an_encrypted_store_whose_key_is_gone_is_refused_and_no_new_key_is_made() {
    let h = Home::new();
    h.ok("alice", &["post", "r", "kept"]);
    for k in key_files(&h) {
        std::fs::remove_file(k).unwrap();
    }
    let err = h.fail("alice", &["read", "r"]);
    assert!(err.contains("klatch admin recover"), "{err}");
    assert!(
        key_files(&h).is_empty(),
        "a new key was made over an existing store"
    );
}

#[test]
fn a_hook_with_the_key_gone_says_so_in_the_context_and_does_not_fail_the_session() {
    let h = Home::new();
    h.ok("alice", &["post", "r", "kept"]);
    for k in key_files(&h) {
        std::fs::remove_file(k).unwrap();
    }
    let o = h.run("alice", &["hook", "--event", "UserPromptSubmit"]);
    assert!(o.status.success());
    let out = String::from_utf8_lossy(&o.stdout).into_owned();
    assert!(out.contains("klatch admin recover"), "{out}");
}

#[test]
fn the_key_commands_need_a_real_terminal_like_every_admin_command() {
    let h = Home::new();
    // a passphrase is set, so the refusal is for the missing terminal (#1233)
    h.set_passphrase();
    h.ok("alice", &["join", "r"]);
    for args in [
        vec!["admin", "recovery"],
        vec!["admin", "recover"],
        vec!["admin", "rotate-key"],
    ] {
        let err = h.fail("alice", &args);
        assert!(err.contains("terminal"), "{args:?}: {err}");
    }
}

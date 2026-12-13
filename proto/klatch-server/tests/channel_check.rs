//! `klatch-server channel --check` (#2784): a dry start that validates the member name and the store, prints one line
//! and exits 0 or 1. It is what `klatch doctor` runs for a registered channel entry. Throwaway home and key directory,
//! cleared environment: the live store and the keychain are never touched.

use std::path::PathBuf;
use std::process::{Command, Output};

fn home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("klatch-check-{}-{tag}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn check(home: &PathBuf, name: Option<&str>) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_klatch-server"));
    c.args(["channel", "--check"])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home)
        .env("KLATCH_HOME", home)
        .env("KLATCH_KEY_DIR", home.join("keys"));
    if let Some(n) = name {
        c.env("KLATCH_NAME", n);
    }
    c.output().unwrap()
}

#[test]
fn no_name_exits_one_with_one_line_naming_klatch_name() {
    let h = home("noname");
    let out = check(&h, None);
    assert_eq!(out.status.code(), Some(1));
    let text =
        String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    assert!(text.contains("KLATCH_NAME"), "{text}");
    assert_eq!(text.trim().lines().count(), 1, "{text}");
    let _ = std::fs::remove_dir_all(&h);
}

#[test]
fn a_bad_name_exits_one() {
    let h = home("badname");
    let out = check(&h, Some("bad name"));
    assert_eq!(out.status.code(), Some(1));
    let _ = std::fs::remove_dir_all(&h);
}

#[test]
fn a_good_name_exits_zero_with_ok_and_creates_nothing() {
    let h = home("good");
    let out = check(&h, Some("seat-one"));
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.starts_with("ok"), "{text}");
    assert_eq!(text.trim().lines().count(), 1, "{text}");
    assert!(!h.join("keys").exists(), "the check made a key directory");
    let _ = std::fs::remove_dir_all(&h);
}

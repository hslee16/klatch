//! A hook that finds no store and no key exits 0, prints nothing and creates nothing (#2903): a session that never
//! joined must leave no directory, store or key behind, whatever directory it runs in.
mod common;

use common::*;
use std::process::Command;

fn entries(dir: &std::path::Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .map(|d| {
            d.map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default()
}

const EVENTS: [&str; 6] = [
    "SessionStart",
    "UserPromptSubmit",
    "PostToolUse",
    "Stop",
    "SessionEnd",
    "PreToolUse",
];

#[test]
fn a_hook_in_an_empty_home_prints_nothing_and_creates_nothing() {
    let h = Home::new();
    for event in EVENTS {
        let o = hook_as_session(&h, Some("alice"), "s1", &["hook", "--event", event]);
        assert!(o.status.success(), "{event}");
        assert_eq!(out(&o), "", "{event} prints nothing");
        assert_eq!(
            entries(&h.0),
            Vec::<String>::new(),
            "{event} creates nothing"
        );
    }
}

#[test]
fn a_hook_whose_home_does_not_exist_does_not_make_it_or_its_key_directory() {
    let h = Home::new();
    let home = h.0.join("never-made");
    let keys = h.0.join("keys-never-made");
    for event in EVENTS {
        let o = Command::new(env!("CARGO_BIN_EXE_klatch"))
            .env_remove("KLATCH_IDENTITY_FILE")
            .env_clear()
            .env("KLATCH_HOME", &home)
            .env("KLATCH_KEY_DIR", &keys)
            .env("HOME", &h.0)
            .env("KLATCH_NAME", "alice")
            .args(["hook", "--event", event])
            .output()
            .unwrap();
        assert!(o.status.success(), "{event}");
        assert_eq!(out(&o), "", "{event} prints nothing");
        assert!(!home.exists(), "{event} made the home");
        assert!(!keys.exists(), "{event} made the key directory");
    }
    assert_eq!(entries(&h.0), Vec::<String>::new());
}

#[test]
fn a_hook_still_works_where_a_store_exists() {
    let h = Home::new();
    h.ok("alice", &["join", "r"]);
    let o = hook_as_session(
        &h,
        Some("alice"),
        "s1",
        &["hook", "--event", "UserPromptSubmit"],
    );
    assert!(o.status.success());
    assert!(!out(&o).contains("could not read"), "{}", out(&o));
}

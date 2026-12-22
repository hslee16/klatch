//! The 3500 s `--wake` hook is retired (#3168, owner decision 2026-12-22): `init --wake` is refused and points at the inbox
//! wake, which says it needs Claude Code 2.1.224 or later and checks the `claude` on PATH when there is one. `--no-wake`
//! still removes a hook an older klatch wrote, and `doctor` says such a hook is retired.
mod common;

use common::*;
use std::io::Write as _;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

/// A directory with a fake `claude` that prints `version` for `--version`.
fn fake_claude(s: &Setup, version: &str) -> PathBuf {
    let dir = s.home().join("fake-bin");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("claude");
    std::fs::write(
        &file,
        format!("#!/bin/sh\necho \"{version} (Claude Code)\"\n"),
    )
    .unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
    dir
}

/// `klatch init ARGS` with `PATH` set to `path` (a fake `claude` directory) and nothing else.
fn init_with_path(s: &Setup, args: &[&str], path: &PathBuf) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_klatch"))
        .env_remove("KLATCH_IDENTITY_FILE")
        .env_clear()
        .current_dir(s.project())
        .env("HOME", s.home())
        .env("PATH", path)
        .arg("init")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"").unwrap();
    child.wait_with_output().unwrap()
}

fn all(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

#[test]
fn init_wake_is_refused_with_a_pointer_to_the_inbox_wake_and_writes_nothing() {
    let s = Setup::new();
    let o = s.init(&["--scope", "project", "--yes", "--wake"], "");
    assert!(!o.status.success(), "{}", all(&o));
    let t = all(&o);
    assert!(t.contains("--wake is retired"), "{t}");
    assert!(t.contains("--wake-inbox"), "{t}");
    assert!(t.contains("2.1.224"), "{t}");
    assert!(!s.project_settings().exists(), "wrote something");
}

#[test]
fn no_wake_still_removes_a_wake_hook_an_older_klatch_wrote() {
    let s = Setup::new();
    std::fs::create_dir_all(s.project().join(".claude")).unwrap();
    let hook = |event: &str| {
        serde_json::json!([{"hooks": [{"type": "command", "asyncRewake": true,
            "command": "klatch --discover wake --event ".to_string() + event}]}])
    };
    let old =
        serde_json::json!({"hooks": {"SessionStart": hook("SessionStart"), "Stop": hook("Stop")}});
    std::fs::write(s.project_settings(), old.to_string()).unwrap();
    let o = s.init(&["--scope", "project", "--yes", "--no-wake"], "");
    assert!(o.status.success(), "{}", all(&o));
    let text = std::fs::read_to_string(s.project_settings()).unwrap_or_default();
    assert!(!text.contains("asyncRewake"), "{text}");
}

#[test]
fn the_inbox_wake_says_it_needs_claude_code_2_1_224() {
    let s = Setup::new();
    let o = s.init(&["--scope", "project", "--yes", "--wake-inbox"], "");
    assert!(o.status.success(), "{}", all(&o));
    assert!(
        all(&o).contains("Claude Code 2.1.224 or later"),
        "{}",
        all(&o)
    );
}

#[test]
fn an_older_claude_on_path_stops_the_inbox_wake_and_writes_nothing() {
    let s = Setup::new();
    let path = fake_claude(&s, "2.1.200");
    let o = init_with_path(&s, &["--scope", "project", "--yes", "--wake-inbox"], &path);
    assert!(!o.status.success(), "{}", all(&o));
    let t = all(&o);
    assert!(t.contains("2.1.200") && t.contains("2.1.224"), "{t}");
    assert!(!s.project_settings().exists(), "wrote something");
}

#[test]
fn a_new_enough_claude_on_path_lets_the_inbox_wake_install() {
    let s = Setup::new();
    let path = fake_claude(&s, "2.1.224");
    let o = init_with_path(&s, &["--scope", "project", "--yes", "--wake-inbox"], &path);
    assert!(o.status.success(), "{}", all(&o));
    assert!(s.project_settings().exists());
}

#[test]
fn uninstall_removes_the_inbox_wake_hook_too() {
    let s = Setup::new();
    let o = s.init(&["--scope", "project", "--yes", "--wake-inbox"], "");
    assert!(o.status.success(), "{}", all(&o));
    assert!(
        std::fs::read_to_string(s.project_settings())
            .unwrap()
            .contains("wake --inbox")
    );
    let o = s.init(&["--uninstall", "--scope", "project", "--yes"], "");
    assert!(o.status.success(), "{}", all(&o));
    let left = std::fs::read_to_string(s.project_settings()).unwrap_or_default();
    assert!(!left.contains("wake --inbox"), "left behind: {left}");
}
